use anyhow::Result;
use omarchy_core::io::{atomic_write_str, FileLock};
use omarchy_core::paths;
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

unsafe extern "C" {
    fn omarchy_vips_webp_thumb(
        src_path: *const libc::c_char,
        dst_tmp_path: *const libc::c_char,
        width: libc::c_int,
        height: libc::c_int,
        quality: libc::c_int,
    ) -> libc::c_int;
}

pub fn thumb_cache_dir() -> PathBuf {
    paths::omarchy_cache_dir().join("image-selector-v5")
}

pub fn thumb_key(resolved: &Path, size: u64, mtime_ns: i128) -> String {
    let mut hasher = Sha256::new();
    let payload = format!("{}:{size}:{mtime_ns}", resolved.display());
    hasher.update(payload.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(24);
    for b in &digest[..12] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

pub fn thumb_path_for(image_path: &Path, cache_dir: &Path) -> (String, String) {
    let Ok(resolved) = fs::canonicalize(image_path) else {
        return (image_path.to_string_lossy().into_owned(), String::new());
    };
    let Ok(meta) = fs::metadata(&resolved) else {
        return (resolved.to_string_lossy().into_owned(), String::new());
    };
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i128)
        .unwrap_or(0);
    let key = thumb_key(&resolved, meta.len(), mtime_ns);
    let target = cache_dir.join(format!("{key}.webp"));
    (
        resolved.to_string_lossy().into_owned(),
        target.to_string_lossy().into_owned(),
    )
}

pub fn generate_one_webp(source: &Path, target: &Path) -> bool {
    if target.is_file() {
        return true;
    }
    if let Some(parent) = target.parent() {
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("thumb");
    let pid = std::process::id();
    let tid = std::thread::current().id();
    let tmp = target.with_file_name(format!(".{stem}.{pid}.{tid:?}.tmp.webp"));

    let Ok(c_src) = CString::new(source.to_string_lossy().as_bytes()) else {
        return false;
    };
    let Ok(c_tmp) = CString::new(tmp.to_string_lossy().as_bytes()) else {
        return false;
    };

    let rc = unsafe { omarchy_vips_webp_thumb(c_src.as_ptr(), c_tmp.as_ptr(), 1600, 900, 90) };
    if rc == 0 && tmp.is_file() {
        if fs::rename(&tmp, target).is_ok() {
            return true;
        }
    }
    let _ = fs::remove_file(&tmp);
    false
}

pub fn run_jobs(jobs: &[(String, String)], max_threads: usize, nice_level: i32) {
    if jobs.is_empty() {
        return;
    }
    unsafe {
        libc::nice(nice_level);
    }
    let threads = max_threads.max(1);
    if let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(threads).build() {
        pool.install(|| {
            jobs.par_iter().for_each(|(src, dst)| {
                generate_one_webp(Path::new(src), Path::new(dst));
            });
        });
    } else {
        for (src, dst) in jobs {
            generate_one_webp(Path::new(src), Path::new(dst));
        }
    }
}

pub fn queue_jobs(jobs: &[(String, String)], wait: bool, interactive_delay_ms: u64) -> Result<()> {
    if jobs.is_empty() {
        return Ok(());
    }
    let cache = thumb_cache_dir();
    fs::create_dir_all(&cache)?;

    if wait {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get().min(8))
            .unwrap_or(4);
        run_jobs(jobs, workers, 10);
        return Ok(());
    }

    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let q_path = cache.join(format!("queue-{ns}.json"));
    let json = serde_json::to_string(jobs)?;
    atomic_write_str(&q_path, &json)?;

    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("menu-images")
        .arg("--worker")
        .arg("--delay-ms")
        .arg(interactive_delay_ms.to_string())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    unsafe {
        use std::os::unix::process::CommandExt;
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let _ = cmd.spawn();
    Ok(())
}

pub fn run_worker(delay_ms: u64) -> Result<()> {
    let cache = thumb_cache_dir();
    fs::create_dir_all(&cache)?;

    if delay_ms > 0 {
        std::thread::sleep(Duration::from_millis(delay_ms));
    }

    let lock_path = cache.join("worker.lock");
    let mut lock = None;
    for attempt in 0..20 {
        if let Some(guard) = FileLock::try_acquire(&lock_path)? {
            lock = Some(guard);
            break;
        }
        if attempt == 19 {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _lock = lock;

    loop {
        let mut queue_files = Vec::new();
        if let Ok(entries) = fs::read_dir(&cache) {
            for e in entries.flatten() {
                let p = e.path();
                let name = e.file_name();
                let name = name.to_string_lossy();
                if name.starts_with("queue-") && name.ends_with(".json") && p.is_file() {
                    queue_files.push(p);
                }
            }
        }
        queue_files.sort();
        if queue_files.is_empty() {
            break;
        }

        let mut tasks: BTreeMap<String, String> = BTreeMap::new();
        for q in queue_files {
            if let Ok(raw) = fs::read_to_string(&q) {
                if let Ok(items) = serde_json::from_str::<Vec<[String; 2]>>(&raw) {
                    for [src, dst] in items {
                        tasks.insert(dst, src);
                    }
                }
            }
            let _ = fs::remove_file(&q);
        }

        let pairs: Vec<(String, String)> = tasks
            .into_iter()
            .map(|(dst, src)| (src, dst))
            .collect();
        // Interactive worker uses 2 low-priority threads so QtQuick/Vega stays 60 FPS.
        let threads = if delay_ms > 0 { 2 } else { 6 };
        run_jobs(&pairs, threads, 15);
    }

    Ok(())
}


