use anyhow::{bail, Result};
use base64::Engine;
use omarchy_core::io::{atomic_write_str, wait_for_file_inotify};
use omarchy_core::ipc::qs_ipc_call;
use omarchy_core::paths;
use rayon::prelude::*;
use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::index::is_image_ext;
use crate::thumbs::{queue_jobs, run_worker, thumb_cache_dir, thumb_path_for};

#[derive(Debug, Clone, Default)]
pub struct MenuImagesArgs {
    pub selected: String,
    pub print_name: bool,
    pub show_labels: bool,
    pub filterable: bool,
    pub lazy_thumbnails: bool,
    pub prepare_only: bool,
    pub preload: bool,
    pub cache_only: bool,
    pub rows_only: bool,
    pub worker: bool,
    pub delay_ms: u64,
    pub dirs: Vec<String>,
    pub precomputed_rows: Option<String>,
    pub precomputed_jobs: Option<Vec<(String, String)>>,
}

fn scan_dirs(dirs: &[String]) -> Vec<PathBuf> {
    let mut values = Vec::new();
    let mut seen: HashSet<(u64, u64)> = HashSet::new();
    for folder in dirs {
        let p = PathBuf::from(folder);
        if !p.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&p) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        children.sort();
        for path in children {
            if !path.is_file() || !is_image_ext(&path) {
                continue;
            }
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            let id = (meta.dev(), meta.ino());
            if !seen.insert(id) {
                continue;
            }
            values.push(path);
        }
    }
    values
}

pub fn build_rows(dirs: &[String], selected: &str) -> (String, String, Vec<(String, String)>) {
    if dirs.len() == 1 {
        let folder = PathBuf::from(&dirs[0]);
        let precomputed = folder.join(".rows.tsv");
        if precomputed.is_file() {
            if let Ok(content) = fs::read_to_string(&precomputed) {
                let wanted = if !selected.is_empty() {
                    fs::canonicalize(selected).ok()
                } else {
                    None
                };
                let mut selected_path = String::new();
                if let Some(ref w) = wanted {
                    for line in content.lines() {
                        if let Some(first) = line.split('\t').next() {
                            if first == selected {
                                selected_path = first.to_string();
                                break;
                            }
                            if let Ok(canon) = fs::canonicalize(first) {
                                if &canon == w {
                                    selected_path = first.to_string();
                                    break;
                                }
                            }
                        }
                    }
                }
                let mut jobs = Vec::new();
                let jobs_file = folder.join(".thumb-jobs.json");
                if let Ok(raw_jobs) = fs::read_to_string(&jobs_file) {
                    if let Ok(parsed) = serde_json::from_str::<Vec<[String; 2]>>(&raw_jobs) {
                        for [s, d] in parsed {
                            jobs.push((s, d));
                        }
                    }
                }
                return (content, selected_path, jobs);
            }
        }
    }

    let cache = thumb_cache_dir();
    let _ = fs::create_dir_all(&cache);
    let wanted = if !selected.is_empty() {
        fs::canonicalize(selected).ok()
    } else {
        None
    };

    let scanned = scan_dirs(dirs);
    let computed: Vec<(String, String, String)> = scanned
        .par_iter()
        .map(|path| {
            let (resolved, thumb) = thumb_path_for(path, &cache);
            let thumb_exists = !thumb.is_empty() && Path::new(&thumb).is_file();
            let orig = path.to_string_lossy().into_owned();
            let target = if thumb_exists { thumb.clone() } else { orig.clone() };
            (orig, resolved, if thumb_exists { String::new() } else { thumb } + "\0" + &target)
        })
        .collect();

    let mut rows = Vec::with_capacity(computed.len());
    let mut jobs = Vec::new();
    let mut selected_path = String::new();

    for (orig, resolved, packed) in computed {
        let (pending_thumb, target) = packed.split_once('\0').unwrap_or(("", ""));
        if !pending_thumb.is_empty() {
            jobs.push((resolved.clone(), pending_thumb.to_string()));
        }
        rows.push(format!("{orig}\t{target}"));
        if let Some(ref w) = wanted {
            if selected_path.is_empty() && (orig == selected || Path::new(&resolved) == w.as_path()) {
                selected_path = orig;
            }
        }
    }

    (rows.join("\n"), selected_path, jobs)
}

pub fn run_menu_images(args: MenuImagesArgs) -> Result<Option<String>> {
    if args.worker {
        run_worker(args.delay_ms)?;
        return Ok(None);
    }
    let dirs: Vec<String> = args
        .dirs
        .iter()
        .flat_map(|g| g.lines())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();
    if dirs.is_empty() {
        bail!("At least one image directory is required");
    }

    let (rows, selected, jobs) = if let Some(pre_rows) = args.precomputed_rows {
        (
            pre_rows,
            args.selected.clone(),
            args.precomputed_jobs.unwrap_or_default(),
        )
    } else {
        build_rows(&dirs, &args.selected)
    };
    if args.rows_only {
        print!("{rows}");
        if !rows.is_empty() && !rows.ends_with('\n') {
            println!();
        }
        return Ok(None);
    }
    if args.cache_only {
        queue_jobs(&jobs, true, 0)?;
        return Ok(None);
    }
    if args.prepare_only {
        return Ok(None);
    }

    // Defer background WebP encoding by 350ms so ImagePicker entrance animation stays at 60 FPS.
    let delay = if args.preload { 0 } else { 350 };
    let _ = queue_jobs(&jobs, false, delay);

    let encoded = base64::engine::general_purpose::STANDARD.encode(rows.as_bytes());
    let cache = thumb_cache_dir();
    let mut image_dirs = String::new();
    let mut final_encoded = encoded;

    if final_encoded.len() > 32768 {
        let joined = dirs.join("\n");
        if joined.len() > 32768 {
            let combined = cache.join("combined");
            fs::create_dir_all(&combined)?;
            let mut body = rows.clone();
            if !body.ends_with('\n') {
                body.push('\n');
            }
            atomic_write_str(&combined.join(".rows.tsv"), &body)?;
            image_dirs = combined.to_string_lossy().into_owned();
        } else {
            image_dirs = joined;
        }
        final_encoded.clear();
    }

    if args.preload {
        if image_dirs.is_empty() {
            let show = args.show_labels.to_string();
            let filt = args.filterable.to_string();
            let _ = qs_ipc_call(
                &[
                    "image-selector",
                    "preload",
                    &final_encoded,
                    &selected,
                    &show,
                    &filt,
                ],
                Duration::from_secs(2),
            );
        }
        return Ok(None);
    }

    let runtime = paths::xdg_runtime_dir();
    let pid = std::process::id();
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let temp_dir = runtime.join(format!("omarchy-picker-{pid}-{ns}"));
    fs::create_dir_all(&temp_dir)?;

    struct TempCleanup(PathBuf);
    impl Drop for TempCleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = TempCleanup(temp_dir.clone());

    let selection_file = temp_dir.join("selection");
    let done_file = temp_dir.join("done");
    let selection_str = selection_file.to_string_lossy().into_owned();
    let done_str = done_file.to_string_lossy().into_owned();
    let show = args.show_labels.to_string();
    let filt = args.filterable.to_string();

    let ipc_timeout_secs: u64 = std::env::var("OMARCHY_SHELL_IPC_TIMEOUT")
        .ok()
        .and_then(|v| v.trim_end_matches('s').parse().ok())
        .unwrap_or(5);

    let started = Instant::now();
    let resp = qs_ipc_call(
        &[
            "image-selector",
            "open",
            &image_dirs,
            &final_encoded,
            &selected,
            &selection_str,
            &done_str,
            &show,
            &filt,
        ],
        Duration::from_secs(ipc_timeout_secs),
    )?;
    if resp.trim() != "ok" {
        bail!("Image selector did not accept the request: {}", resp.trim());
    }

    let _ = fs::create_dir_all(&cache);
    let last_open = serde_json::json!({
        "rows": rows.lines().count(),
        "ipc_seconds": (started.elapsed().as_secs_f64() * 10000.0).round() / 10000.0,
        "accepted": true,
    });
    let _ = atomic_write_str(&cache.join("last-open.json"), &last_open.to_string());

    // Wait via kernel inotify (0% CPU) instead of 50ms sleep polling.
    let _completed = wait_for_file_inotify(&done_file, Duration::from_secs(2), || {
        qs_ipc_call(&["image-selector", "ping"], Duration::from_secs(1)).is_ok()
    })?;

    if selection_file.is_file() {
        let value = fs::read_to_string(&selection_file)?.trim().to_string();
        if value.is_empty() {
            return Ok(None);
        }
        if args.print_name {
            let stem = Path::new(&value)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&value)
                .to_string();
            return Ok(Some(stem));
        }
        return Ok(Some(value));
    }

    Ok(None)
}
