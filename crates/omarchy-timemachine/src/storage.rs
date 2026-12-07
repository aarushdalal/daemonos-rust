use crate::discovery::discover_all_configs;
use chrono::Local;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use omarchy_core::io::atomic_write_bytes;
use omarchy_core::paths;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone)]
pub struct StoragePaths {
    pub home: PathBuf,
    pub storage_dir: PathBuf,
    pub objects_dir: PathBuf,
    pub snapshots_dir: PathBuf,
    pub thumbnails_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub index_file: PathBuf,
    pub settings_file: PathBuf,
    pub experiment_file: PathBuf,
    pub log_file: PathBuf,
}

impl StoragePaths {
    pub fn for_home(home: PathBuf) -> Self {
        let storage_dir = home.join(".local/share/omarchy-timemachine");
        Self::with_storage(home, storage_dir)
    }

    pub fn with_storage(home: PathBuf, storage_dir: PathBuf) -> Self {
        Self {
            home,
            objects_dir: storage_dir.join("objects"),
            snapshots_dir: storage_dir.join("snapshots"),
            thumbnails_dir: storage_dir.join("thumbnails"),
            logs_dir: storage_dir.join("logs"),
            index_file: storage_dir.join("index.json"),
            settings_file: storage_dir.join("settings.json"),
            experiment_file: storage_dir.join("experiment.json"),
            log_file: storage_dir.join("logs/timemachine.log"),
            storage_dir,
        }
    }

    pub fn ensure_dirs(&self) {
        for d in [
            &self.storage_dir,
            &self.objects_dir,
            &self.snapshots_dir,
            &self.thumbnails_dir,
            &self.logs_dir,
        ] {
            let _ = fs::create_dir_all(d);
            let _ = fs::set_permissions(d, fs::Permissions::from_mode(0o700));
        }
    }
}

pub fn default_paths() -> StoragePaths {
    StoragePaths::for_home(paths::home_dir())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub auto_snapshots: bool,
    pub max_snapshots: usize,
    pub max_storage_mb: u64,
    pub enabled_categories: Vec<String>,
    pub extra_paths: Vec<String>,
    pub capture_screenshots: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_snapshots: true,
            max_snapshots: 50,
            max_storage_mb: 1024,
            enabled_categories: [
                "Hyprland",
                "Omarchy",
                "Plugins",
                "Themes",
                "Applications",
                "Scripts",
                "Antigravity",
            ]
            .into_iter()
            .map(str::to_string)
            .collect(),
            extra_paths: Vec::new(),
            capture_screenshots: true,
        }
    }
}

pub fn log_event(p: &StoragePaths, action: &str, details: &str, status: &str) {
    p.ensure_dirs();
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&p.log_file) {
        let ts = Local::now().format("%Y-%m-%dT%H:%M:%S%.6f").to_string();
        let _ = writeln!(f, "[{ts}] [{status}] [{action}] {details}");
    }
}

pub fn get_settings(p: &StoragePaths) -> Settings {
    p.ensure_dirs();
    if !p.settings_file.exists() {
        let def = Settings::default();
        let _ = save_settings(p, &def);
        return def;
    }
    fs::read_to_string(&p.settings_file)
        .ok()
        .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
        .unwrap_or_default()
}

pub fn save_settings(p: &StoragePaths, settings: &Settings) -> anyhow::Result<()> {
    p.ensure_dirs();
    let json_txt = serde_json::to_string_pretty(settings)?;
    atomic_write_bytes(&p.settings_file, json_txt.as_bytes(), None)
}

pub fn cas_object_path(p: &StoragePaths, hash: &str) -> PathBuf {
    let (prefix, rest) = hash.split_at(hash.len().min(2));
    p.objects_dir.join(prefix).join(rest)
}

pub fn cas_store_bytes(p: &StoragePaths, data: &[u8]) -> anyhow::Result<(String, u64, u64, bool)> {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let hex: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let target = cas_object_path(p, &hex);
    let uncomp_len = data.len() as u64;

    if let Ok(md) = fs::metadata(&target) {
        return Ok((hex, md.len(), uncomp_len, false));
    }

    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::new(6));
    encoder.write_all(data)?;
    let compressed = encoder.finish()?;
    let comp_len = compressed.len() as u64;
    atomic_write_bytes(&target, &compressed, None)?;
    Ok((hex, comp_len, uncomp_len, true))
}

pub fn cas_store_file(p: &StoragePaths, path: &Path) -> anyhow::Result<(String, u64, u64, bool)> {
    let bytes = fs::read(path)?;
    cas_store_bytes(p, &bytes)
}

pub fn cas_get_bytes(p: &StoragePaths, hash: &str) -> anyhow::Result<Vec<u8>> {
    let target = cas_object_path(p, hash);
    let compressed = fs::read(&target)
        .map_err(|_| anyhow::anyhow!("Object {hash} not found in CAS"))?;
    let mut decoder = ZlibDecoder::new(compressed.as_slice());
    let mut out = Vec::new();
    decoder.read_to_end(&mut out)?;
    Ok(out)
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub fn get_omarchy_version(home: &Path) -> String {
    let ver_file = home.join(".local/share/omarchy/version");
    if let Ok(s) = fs::read_to_string(ver_file) {
        let t = s.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    "Omarchy Quattro".to_string()
}

pub fn get_active_theme(home: &Path) -> String {
    let link = home.join(".local/state/omarchy/current/theme");
    if let Ok(resolved) = fs::canonicalize(link)
        && let Some(name) = resolved.file_name().and_then(|n| n.to_str())
    {
        return name
            .split('-')
            .map(|w| {
                let mut ch = w.chars();
                match ch.next() {
                    None => String::new(),
                    Some(c) => c.to_uppercase().collect::<String>() + ch.as_str(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
    }
    "Default Theme".to_string()
}

fn capture_screenshot(p: &StoragePaths, snap_id: &str) -> Option<String> {
    let settings = get_settings(p);
    if !settings.capture_screenshots {
        return None;
    }
    p.ensure_dirs();
    let thumb_name = format!("{snap_id}.jpg");
    let thumb_path = p.thumbnails_dir.join(&thumb_name);
    let tmp_screen = p.storage_dir.join(format!(".tmp_screen_{snap_id}.png"));

    let st = Command::new("grim")
        .arg(&tmp_screen)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;
    if !st.success() || !tmp_screen.exists() {
        let _ = fs::remove_file(&tmp_screen);
        return None;
    }

    let resize = Command::new("magick")
        .args([
            tmp_screen.to_str()?,
            "-resize",
            "320x180^",
            "-gravity",
            "center",
            "-extent",
            "320x180",
            "-quality",
            "85",
            thumb_path.to_str()?,
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if resize.is_err() {
        let _ = fs::copy(&tmp_screen, &thumb_path);
    }
    let _ = fs::remove_file(&tmp_screen);
    if fs::metadata(&thumb_path).map(|m| m.len() > 0).unwrap_or(false) {
        Some(format!("thumbnails/{thumb_name}"))
    } else {
        None
    }
}

pub fn load_index(p: &StoragePaths) -> Vec<Value> {
    p.ensure_dirs();
    if let Ok(raw) = fs::read_to_string(&p.index_file)
        && let Ok(Value::Array(arr)) = serde_json::from_str(&raw)
    {
        return arr;
    }
    rebuild_index(p)
}

pub fn rebuild_index(p: &StoragePaths) -> Vec<Value> {
    p.ensure_dirs();
    let mut entries = Vec::new();
    if let Ok(rd) = fs::read_dir(&p.snapshots_dir) {
        for e in rd.flatten() {
            let path = e.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            if let Ok(raw) = fs::read_to_string(&path)
                && let Ok(snap) = serde_json::from_str::<Value>(&raw)
            {
                let file_count = snap
                    .get("fileCount")
                    .and_then(|v| v.as_u64())
                    .unwrap_or_else(|| {
                        snap.get("files")
                            .and_then(|f| f.as_object())
                            .map(|o| o.len() as u64)
                            .unwrap_or(0)
                    });
                entries.push(json!({
                    "id": snap.get("id").cloned().unwrap_or(Value::Null),
                    "name": snap.get("name").cloned().unwrap_or(Value::Null),
                    "description": snap.get("description").cloned().unwrap_or(json!("")),
                    "trigger": snap.get("trigger").cloned().unwrap_or(json!("manual")),
                    "timestamp": snap.get("timestamp").cloned().unwrap_or(json!(0)),
                    "isoTime": snap.get("isoTime").cloned().unwrap_or(json!("")),
                    "theme": snap.get("theme").cloned().unwrap_or(json!("Default")),
                    "pinned": snap.get("pinned").cloned().unwrap_or(json!(false)),
                    "tags": snap.get("tags").cloned().unwrap_or(json!([])),
                    "thumbnail": snap.get("thumbnail").cloned().unwrap_or(Value::Null),
                    "totalSize": snap.get("totalSize").cloned().unwrap_or(json!(0)),
                    "storageSize": snap.get("storageSize").cloned().unwrap_or(json!(0)),
                    "fileCount": file_count,
                    "changedFilesCount": snap.get("changedFilesCount").cloned().unwrap_or(json!(0)),
                    "notes": snap.get("notes").cloned().unwrap_or(json!("")),
                }));
            }
        }
    }
    entries.sort_by(|a, b| {
        let ta = a.get("timestamp").and_then(|v| v.as_i64()).unwrap_or(0);
        let tb = b.get("timestamp").and_then(|v| v.as_i64()).unwrap_or(0);
        tb.cmp(&ta)
    });
    if let Ok(txt) = serde_json::to_string_pretty(&entries) {
        let _ = atomic_write_bytes(&p.index_file, txt.as_bytes(), None);
    }
    entries
}

pub fn get_snapshot(p: &StoragePaths, snapshot_id: &str) -> Option<Value> {
    let path = p.snapshots_dir.join(format!("{snapshot_id}.json"));
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn get_latest_snapshot(p: &StoragePaths) -> Option<Value> {
    let index = load_index(p);
    let id = index.first()?.get("id")?.as_str()?;
    get_snapshot(p, id)
}

pub fn create_snapshot(
    p: &StoragePaths,
    name: Option<&str>,
    trigger: &str,
    tags: &[String],
    notes: &str,
    no_screenshot: bool,
) -> anyhow::Result<Value> {
    p.ensure_dirs();
    let settings = get_settings(p);
    let discovered = discover_all_configs(
        &p.home,
        Some(&settings.enabled_categories),
        Some(&settings.extra_paths),
    );

    let now = Local::now();
    let ts_str = now.format("%Y%m%d-%H%M%S").to_string();
    let rand_seed = format!("{}_{}_{}", now.timestamp_nanos_opt().unwrap_or(0), std::process::id(), discovered.len());
    let hex6 = &sha256_hex(rand_seed.as_bytes())[..6];
    let snap_id = format!("snap-{ts_str}-{hex6}");
    let timestamp = now.timestamp();
    let iso_time = now.format("%Y-%m-%dT%H:%M:%S%.6f").to_string();
    let omarchy_ver = get_omarchy_version(&p.home);
    let theme = get_active_theme(&p.home);

    let latest = get_latest_snapshot(p);
    let latest_files = latest
        .as_ref()
        .and_then(|l| l.get("files"))
        .and_then(|f| f.as_object())
        .cloned()
        .unwrap_or_default();

    let items: Vec<_> = discovered.into_iter().collect();
    let stored: Vec<_> = items
        .into_par_iter()
        .filter_map(|(rel_path, meta)| {
            let abs = PathBuf::from(&meta.abs_path);
            let (hash, comp_size, uncomp_size, was_new) = cas_store_file(p, &abs).ok()?;
            Some((rel_path, meta, hash, comp_size, uncomp_size, was_new))
        })
        .collect();

    let mut snapshot_files = BTreeMap::new();
    let mut total_size: u64 = 0;
    let mut new_blobs_size: u64 = 0;
    let mut changed_count: usize = 0;
    let mut changed_names: Vec<String> = Vec::new();

    for (rel_path, meta, hash, comp_size, uncomp_size, was_new) in stored {
        total_size += uncomp_size;
        if was_new {
            new_blobs_size += comp_size;
        }
        snapshot_files.insert(
            rel_path.clone(),
            json!({
                "hash": hash,
                "size": uncomp_size,
                "mode": meta.mode,
                "mtime": meta.mtime,
                "category": meta.category,
            }),
        );
        let prev_hash = latest_files
            .get(&rel_path)
            .and_then(|v| v.get("hash"))
            .and_then(|v| v.as_str());
        if prev_hash != Some(hash.as_str()) {
            changed_count += 1;
            if let Some(fname) = Path::new(&rel_path).file_name().and_then(|s| s.to_str()) {
                changed_names.push(fname.to_string());
            }
        }
    }

    for old_rel in latest_files.keys() {
        if !snapshot_files.contains_key(old_rel) {
            changed_count += 1;
            if let Some(fname) = Path::new(old_rel).file_name().and_then(|s| s.to_str()) {
                changed_names.push(format!("-{fname}"));
            }
        }
    }

    let snap_name = match name {
        Some(n) if !n.trim().is_empty() => n.to_string(),
        _ => match trigger {
            "emergency" => format!("Emergency Safe Point ({})", now.format("%H:%M:%S")),
            "experiment-base" => format!("Experiment Baseline ({})", now.format("%H:%M:%S")),
            "pre-theme-change" => format!("Before Theme Switch ({theme})"),
            "pre-restore" => "Pre-Restore Backup".to_string(),
            _ => format!("Snapshot {}", now.format("%b %d, %H:%M")),
        },
    };

    let description = if changed_count == 0 && latest.is_some() {
        "No configuration changes detected since previous snapshot.".to_string()
    } else {
        let mut sample = changed_names.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
        if changed_names.len() > 4 {
            sample.push_str(&format!(" and {} more", changed_names.len() - 4));
        }
        let plural = if changed_count == 1 { "" } else { "s" };
        format!("{changed_count} file{plural} modified ({sample})")
    };

    let thumbnail = if no_screenshot {
        None
    } else {
        capture_screenshot(p, &snap_id)
    };

    let mut tag_list: Vec<String> = tags.to_vec();
    if trigger != "manual" {
        let title_trig = trigger
            .replace('-', " ")
            .split_whitespace()
            .map(|w| {
                let mut ch = w.chars();
                match ch.next() {
                    None => String::new(),
                    Some(c) => c.to_uppercase().collect::<String>() + ch.as_str(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        if !tag_list.iter().any(|t| t == &title_trig) {
            tag_list.push(title_trig);
        }
    }

    let pinned = trigger == "emergency" || tag_list.iter().any(|t| t == "pinned");
    let parent_id = latest.as_ref().and_then(|l| l.get("id")).cloned().unwrap_or(Value::Null);
    let file_count = snapshot_files.len();

    let manifest = json!({
        "id": snap_id,
        "name": snap_name,
        "description": description,
        "trigger": trigger,
        "timestamp": timestamp,
        "isoTime": iso_time,
        "omarchyVersion": omarchy_ver,
        "theme": theme,
        "pinned": pinned,
        "tags": tag_list,
        "notes": notes,
        "thumbnail": thumbnail,
        "totalSize": total_size,
        "storageSize": new_blobs_size,
        "fileCount": file_count,
        "changedFilesCount": changed_count,
        "parentSnapshotId": parent_id,
        "files": snapshot_files,
    });

    let snap_file = p.snapshots_dir.join(format!("{snap_id}.json"));
    atomic_write_bytes(&snap_file, serde_json::to_string_pretty(&manifest)?.as_bytes(), None)?;
    rebuild_index(p);
    enforce_retention(p);
    log_event(
        p,
        "create_snapshot",
        &format!("Created snapshot {snap_id} '{snap_name}' ({file_count} files, {changed_count} changed)"),
        "INFO",
    );
    Ok(manifest)
}

pub fn update_snapshot_pinned(p: &StoragePaths, snapshot_id: &str, pinned: bool) -> Option<Value> {
    let mut snap = get_snapshot(p, snapshot_id)?;
    snap["pinned"] = json!(pinned);
    let snap_file = p.snapshots_dir.join(format!("{snapshot_id}.json"));
    let txt = serde_json::to_string_pretty(&snap).ok()?;
    atomic_write_bytes(&snap_file, txt.as_bytes(), None).ok()?;
    rebuild_index(p);
    log_event(p, "update_snapshot", &format!("Updated metadata for {snapshot_id}"), "INFO");
    Some(snap)
}

pub fn delete_snapshot(p: &StoragePaths, snapshot_id: &str) -> bool {
    let snap_file = p.snapshots_dir.join(format!("{snapshot_id}.json"));
    if !snap_file.exists() {
        return false;
    }
    if let Some(snap) = get_snapshot(p, snapshot_id)
        && let Some(thumb) = snap.get("thumbnail").and_then(|v| v.as_str())
    {
        let _ = fs::remove_file(p.storage_dir.join(thumb));
    }
    if fs::remove_file(&snap_file).is_err() {
        return false;
    }
    rebuild_index(p);
    let _ = run_gc(p);
    log_event(p, "delete_snapshot", &format!("Deleted snapshot {snapshot_id}"), "INFO");
    true
}

pub fn run_gc(p: &StoragePaths) -> Value {
    p.ensure_dirs();
    let mut referenced = HashSet::new();
    if let Ok(rd) = fs::read_dir(&p.snapshots_dir) {
        for e in rd.flatten() {
            if let Ok(raw) = fs::read_to_string(e.path())
                && let Ok(snap) = serde_json::from_str::<Value>(&raw)
                && let Some(files) = snap.get("files").and_then(|f| f.as_object())
            {
                for f in files.values() {
                    if let Some(h) = f.get("hash").and_then(|v| v.as_str()) {
                        referenced.insert(h.to_string());
                    }
                }
            }
        }
    }

    let mut deleted_count = 0u64;
    let mut reclaimed_bytes = 0u64;
    let mut total_objects = 0u64;
    let mut total_bytes = 0u64;

    if let Ok(prefixes) = fs::read_dir(&p.objects_dir) {
        for pdir in prefixes.flatten() {
            let ppath = pdir.path();
            if !ppath.is_dir() {
                continue;
            }
            let prefix = pdir.file_name().to_string_lossy().into_owned();
            if let Ok(objs) = fs::read_dir(&ppath) {
                for obj in objs.flatten() {
                    let opath = obj.path();
                    if !opath.is_file() {
                        continue;
                    }
                    let h = format!("{prefix}{}", obj.file_name().to_string_lossy());
                    let sz = fs::metadata(&opath).map(|m| m.len()).unwrap_or(0);
                    total_objects += 1;
                    total_bytes += sz;
                    if !referenced.contains(&h) && fs::remove_file(&opath).is_ok() {
                        deleted_count += 1;
                        reclaimed_bytes += sz;
                    }
                }
            }
            let _ = fs::remove_dir(&ppath);
        }
    }

    if deleted_count > 0 {
        log_event(
            p,
            "gc",
            &format!("GC reclaimed {deleted_count} objects ({:.1} KB)", reclaimed_bytes as f64 / 1024.0),
            "INFO",
        );
    }

    json!({
        "orphaned_deleted": deleted_count,
        "bytes_reclaimed": reclaimed_bytes,
        "total_objects": total_objects.saturating_sub(deleted_count),
        "total_storage_bytes": total_bytes.saturating_sub(reclaimed_bytes),
    })
}

pub fn enforce_retention(p: &StoragePaths) {
    let settings = get_settings(p);
    let mut index = load_index(p);
    index.sort_by_key(|s| s.get("timestamp").and_then(|v| v.as_i64()).unwrap_or(0));

    let total_snaps = index.len();
    let mut deleted = Vec::new();
    for s in &index {
        if total_snaps - deleted.len() <= settings.max_snapshots {
            break;
        }
        if !s.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false)
            && let Some(id) = s.get("id").and_then(|v| v.as_str())
        {
            let _ = fs::remove_file(p.snapshots_dir.join(format!("{id}.json")));
            deleted.push(id.to_string());
        }
    }
    if !deleted.is_empty() {
        rebuild_index(p);
        let _ = run_gc(p);
        log_event(
            p,
            "retention",
            &format!("Retention policy pruned {} snapshots", deleted.len()),
            "INFO",
        );
    }
}

pub fn verify_integrity(p: &StoragePaths) -> Value {
    let index = load_index(p);
    let mut missing_blobs = Vec::new();
    let mut corrupted_blobs = Vec::new();
    let mut verified_count = 0usize;
    let mut total_files = 0usize;

    for meta in &index {
        let Some(sid) = meta.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(snap) = get_snapshot(p, sid) else {
            continue;
        };
        if let Some(files) = snap.get("files").and_then(|v| v.as_object()) {
            for (rel, f_info) in files {
                total_files += 1;
                let Some(h) = f_info.get("hash").and_then(|v| v.as_str()) else {
                    continue;
                };
                if !cas_object_path(p, h).exists() {
                    missing_blobs.push(json!({ "snapshot": sid, "file": rel, "hash": h }));
                    continue;
                }
                match cas_get_bytes(p, h) {
                    Ok(bytes) => {
                        if sha256_hex(&bytes) != h {
                            corrupted_blobs.push(json!({ "snapshot": sid, "file": rel, "hash": h }));
                        } else {
                            verified_count += 1;
                        }
                    }
                    Err(e) => {
                        corrupted_blobs.push(json!({
                            "snapshot": sid,
                            "file": rel,
                            "hash": h,
                            "error": e.to_string()
                        }));
                    }
                }
            }
        }
    }

    let ok = missing_blobs.is_empty() && corrupted_blobs.is_empty();
    log_event(
        p,
        "verify",
        &format!("Integrity check completed: healthy={ok}, checked={total_files}"),
        "INFO",
    );
    json!({
        "healthy": ok,
        "snapshots_checked": index.len(),
        "files_checked": total_files,
        "verified_valid": verified_count,
        "missing_blobs": missing_blobs,
        "corrupted_blobs": corrupted_blobs,
    })
}
