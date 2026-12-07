use anyhow::Result;
use omarchy_core::io::{atomic_write_str, stat_sig, StatSig};
use omarchy_core::paths;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::index::{is_image_ext, GalleryIndex, IMAGE_EXTS};
use crate::thumbs::{thumb_cache_dir, thumb_path_for};

#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct SnapshotSigs {
    active: String,
    registry_path: String,
    themes_path: String,
    registry: Option<StatSig>,
    names: Option<StatSig>,
    groups: Option<StatSig>,
    themes: Option<StatSig>,
    stock: Option<StatSig>,
    thumb_cache: Option<StatSig>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SnapshotCache {
    sigs: SnapshotSigs,
    items: serde_json::Value,
    groups: Vec<String>,
    first: HashMap<String, String>,
    recovery: String,
}

#[derive(Deserialize)]
struct RegistryData {
    #[serde(default)]
    wallpapers: HashMap<String, serde_json::Value>,
}

fn list_jobs() -> serde_json::Value {
    let jobs_root = paths::home_dir().join("Projects/wallpaper-importer/data/jobs");
    if !jobs_root.is_dir() {
        return serde_json::json!([]);
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(&jobs_root)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("status.json"))
        .filter(|p| p.is_file())
        .collect();
    entries.sort();
    entries.reverse();

    let mut active = Vec::new();
    let mut finished = Vec::new();
    for p in entries {
        let Ok(raw) = fs::read_to_string(&p) else {
            continue;
        };
        let Ok(mut val) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        if let Some(obj) = val.as_object_mut() {
            obj.remove("results");
            let state = obj.get("state").and_then(|v| v.as_str()).unwrap_or("");
            if state == "running" || state == "pending" {
                active.push(val);
            } else if finished.len() < 4 {
                finished.push(val);
            }
        }
    }
    active.extend(finished);
    serde_json::Value::Array(active)
}

fn fast_snapshot() -> Result<serde_json::Value> {
    let config = paths::omarchy_config_dir();
    let state = paths::omarchy_state_dir();
    let cache_root = paths::omarchy_cache_dir();
    let thumb_cache = thumb_cache_dir();
    let snap_cache = cache_root.join("wallpaper-manager-snapshot.json");
    let registry_path = config.join("wallpaper-library.json");
    let themes_path = config.join("themes");
    let stock_themes = paths::omarchy_path().join("themes");

    let active = fs::read_to_string(state.join("omarchy/current/theme.name"))
        .or_else(|_| fs::read_to_string(state.join("current/theme.name")))
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    let sigs = SnapshotSigs {
        active: active.clone(),
        registry_path: registry_path.to_string_lossy().into_owned(),
        themes_path: themes_path.to_string_lossy().into_owned(),
        registry: stat_sig(&registry_path),
        names: stat_sig(&config.join("theme-names.json")),
        groups: stat_sig(&config.join("theme-groups.json")),
        themes: stat_sig(&themes_path),
        stock: stat_sig(&stock_themes),
        thumb_cache: stat_sig(&thumb_cache),
    };

    if snap_cache.is_file() {
        if let Ok(raw) = fs::read_to_string(&snap_cache) {
            if let Ok(cached) = serde_json::from_str::<SnapshotCache>(&raw) {
                if cached.sigs == sigs {
                    return Ok(serde_json::json!({
                        "jobs": list_jobs(),
                        "items": cached.items,
                        "groups": cached.groups,
                        "first": cached.first,
                        "recovery": cached.recovery,
                    }));
                }
            }
        }
    }

    let idx = GalleryIndex::load_cached()?;
    let reg: RegistryData = fs::read_to_string(&registry_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(RegistryData {
            wallpapers: HashMap::new(),
        });

    let mut rows = Vec::new();
    let mut group_set: BTreeSet<String> = BTreeSet::new();

    for (slug, record) in &reg.wallpapers {
        let Some(obj) = record.as_object() else {
            continue;
        };
        let folder = obj
            .get("installed_theme")
            .and_then(|v| v.as_str())
            .map(PathBuf::from)
            .unwrap_or_else(|| themes_path.join(slug));
        if !folder.is_dir() {
            continue;
        }
        let mut image = obj
            .get("installed_image")
            .and_then(|v| v.as_str())
            .map(PathBuf::from)
            .unwrap_or_else(|| folder.join("preview.jpg"));
        if !image.is_file() {
            if let Ok(entries) = fs::read_dir(folder.join("backgrounds")) {
                let mut imgs: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_file() && is_image_ext(p))
                    .collect();
                imgs.sort();
                if let Some(first) = imgs.into_iter().next() {
                    image = first;
                }
            }
        }
        if image.is_file() {
            let (_, v5) = thumb_path_for(&image, &thumb_cache);
            if !v5.is_empty() && Path::new(&v5).is_file() {
                image = PathBuf::from(v5);
            } else {
                for ext in IMAGE_EXTS {
                    let cand = folder.join(format!("preview.{ext}"));
                    if cand.is_file() {
                        image = cand;
                        break;
                    }
                }
            }
        }
        let title = idx.title_for_slug(slug);
        let group = idx.group_for(slug).to_string();
        if !group.is_empty() {
            group_set.insert(group.clone());
        }
        let wtype = obj.get("type").and_then(|v| v.as_str()).unwrap_or("static");
        let targets = obj
            .get("targets")
            .cloned()
            .unwrap_or_else(|| serde_json::json!(["omarchy"]));
        let origin = obj.get("origin").and_then(|v| v.as_str()).unwrap_or("");
        rows.push(serde_json::json!({
            "slug": slug,
            "title": title,
            "group": group,
            "type": wtype,
            "targets": targets,
            "preview": format!("file://{}", image.display()),
            "active": slug == &active,
            "stock": origin == "omarchy-default",
        }));
    }

    rows.sort_by(|a, b| {
        let ta = a.get("title").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
        let tb = b.get("title").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
        let sa = a.get("slug").and_then(|v| v.as_str()).unwrap_or("");
        let sb = b.get("slug").and_then(|v| v.as_str()).unwrap_or("");
        ta.cmp(&tb).then_with(|| sa.cmp(sb))
    });

    let groups: Vec<String> = group_set.into_iter().collect();
    let recovery = paths::home_dir()
        .join("Projects/wallpaper-importer/data/backups")
        .to_string_lossy()
        .into_owned();
    let items_val = serde_json::Value::Array(rows);
    let cached = SnapshotCache {
        sigs,
        items: items_val.clone(),
        groups: groups.clone(),
        first: idx.first.clone(),
        recovery: recovery.clone(),
    };
    let _ = atomic_write_str(&snap_cache, &serde_json::to_string(&cached)?);

    Ok(serde_json::json!({
        "jobs": list_jobs(),
        "items": items_val,
        "groups": groups,
        "first": idx.first,
        "recovery": recovery,
    }))
}

pub fn handle_manager_request(payload_arg: &str) -> Result<i32> {
    let payload = if payload_arg == "-" {
        let mut line = String::new();
        io::stdin().lock().read_line(&mut line)?;
        line
    } else {
        payload_arg.to_string()
    };

    let req: serde_json::Value = serde_json::from_str(&payload)?;
    let action = req.get("action").and_then(|v| v.as_str()).unwrap_or("snapshot");

    if action == "snapshot" {
        match fast_snapshot() {
            Ok(mut snap) => {
                if let Some(obj) = snap.as_object_mut() {
                    obj.insert("event".into(), serde_json::json!("result"));
                    obj.insert("ok".into(), serde_json::json!(true));
                }
                println!("{}", serde_json::to_string(&snap)?);
                return Ok(0);
            }
            Err(_) => {
                // Fall back to Python if custom registry shape needs full Python discovery.
            }
        }
    }

    let py_backend = paths::home_dir().join("Projects/wallpaper-importer/wallpaper_manager.py");
    let mut child = Command::new("/usr/bin/python3")
        .arg(&py_backend)
        .args(["--request", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(payload.as_bytes())?;
        if !payload.ends_with('\n') {
            stdin.write_all(b"\n")?;
        }
    }
    let st = child.wait()?;
    Ok(st.code().unwrap_or(1))
}
