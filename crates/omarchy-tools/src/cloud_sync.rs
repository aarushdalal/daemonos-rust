use omarchy_core::io::{atomic_write_str, pid_is_alive};
use omarchy_core::paths;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const LEGACY_CLOUD_SYNC: &str = ".local/share/omarchy-legacy-backup/bin/omarchy-cloud-sync";

fn config_file() -> PathBuf {
    paths::home_dir().join(".config/omarchy/cloud-sync.json")
}

fn runtime_dir() -> PathBuf {
    paths::xdg_runtime_dir().join("omarchy-cloud-sync")
}

fn state_file() -> PathBuf {
    paths::xdg_state_home().join("omarchy/cloud-sync/state.json")
}

fn quota_cache_file() -> PathBuf {
    runtime_dir().join("quota_cache.json")
}

fn pid_file() -> PathBuf {
    runtime_dir().join("sync.pid")
}

fn format_bytes(bytes_val: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut val = bytes_val as f64;
    let mut idx = 0usize;
    while val >= 1024.0 && idx < units.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    format!("{val:.1} {}", units[idx])
}

fn load_config(read_only: bool) -> Result<Value, String> {
    let cf = config_file();
    if !read_only {
        let _ = fs::create_dir_all(cf.parent().unwrap());
        let _ = fs::create_dir_all(runtime_dir());
    }
    let raw = fs::read_to_string(&cf)
        .map_err(|_| "Cloud Sync configuration is invalid; no files will be uploaded".to_string())?;
    let mut data: Value = serde_json::from_str(&raw)
        .map_err(|_| "Cloud Sync configuration is invalid; no files will be uploaded".to_string())?;
    if data.get("remote_root").and_then(|v| v.as_str()).is_none_or(|r| r == "Omarchy-Backup") {
        data["remote_root"] = json!("Omarchy");
    }
    Ok(data)
}

fn save_config(cfg: &Value) {
    let cf = config_file();
    if let Ok(txt) = serde_json::to_string_pretty(cfg) {
        let _ = atomic_write_str(&cf, &txt);
    }
    let changes_py = paths::home_dir().join(".local/lib/omarchy-cloud-sync/changes.py");
    if changes_py.is_file()
        && let Ok(txt) = serde_json::to_string(cfg)
    {
        let _ = Command::new("python3")
            .args([
                "-c",
                "import importlib.util, json, sys; s=importlib.util.spec_from_file_location('m', sys.argv[1]); m=importlib.util.module_from_spec(s); s.loader.exec_module(m); m.refresh_documentation(json.loads(sys.argv[2]))",
                &changes_py.to_string_lossy(),
                &txt,
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn load_state() -> Value {
    let sf = state_file();
    if !sf.exists() {
        return json!({
            "active": false,
            "status": "idle",
            "message": "Idle",
            "current_file": "",
            "speed": "0 B/s",
            "bytes_transferred": 0,
            "bytes_total": 0,
            "progress_pct": 0.0,
            "eta_formatted": "0s",
            "active_transfers": [],
            "recent_logs": [],
            "last_sync_time": 0,
            "last_sync_status": "none",
        });
    }
    fs::read_to_string(sf)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({ "active": false, "status": "idle", "message": "Idle" }))
}

fn save_state(state: &Value) {
    let sf = state_file();
    if let Ok(txt) = serde_json::to_string_pretty(state) {
        let _ = atomic_write_str(&sf, &txt);
    }
}

fn check_rclone_status() -> Value {
    let Ok(out) = Command::new("rclone").arg("listremotes").output() else {
        return json!({
            "installed": false,
            "configured": false,
            "status": "not_installed",
            "message": "rclone is not installed. Please run 'sudo pacman -S rclone' to install.",
            "remotes": [],
        });
    };
    if !out.status.success() {
        return json!({
            "installed": true,
            "configured": false,
            "status": "error",
            "message": "Failed to list rclone remotes",
            "remotes": [],
        });
    }
    let remotes: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().trim_end_matches(':').to_string())
        .filter(|l| !l.is_empty())
        .collect();
    if remotes.is_empty() {
        json!({
            "installed": true,
            "configured": false,
            "status": "not_configured",
            "message": "rclone has no remotes configured. Please run 'rclone config'.",
            "remotes": [],
        })
    } else {
        json!({
            "installed": true,
            "configured": true,
            "status": "ready",
            "message": format!("rclone ready ({} remote(s))", remotes.len()),
            "remotes": remotes,
        })
    }
}

fn get_storage_quota(cfg: &Value, r_status: &Value, force_refresh: bool) -> Value {
    let remote = cfg.get("remote").and_then(|v| v.as_str()).unwrap_or("GDrive");
    if !r_status["installed"].as_bool().unwrap_or(false) {
        return json!({
            "remote": remote, "total": 0, "used": 0, "free": 0, "trashed": 0,
            "total_formatted": "Not Installed", "used_formatted": "0 B",
            "free_formatted": "0 B", "trashed_formatted": "0 B",
            "used_pct": 0.0, "last_updated": 0, "error": "rclone is not installed",
            "auth_error": false, "rclone_installed": false, "rclone_configured": false,
        });
    }
    if !r_status["configured"].as_bool().unwrap_or(false) {
        return json!({
            "remote": remote, "total": 0, "used": 0, "free": 0, "trashed": 0,
            "total_formatted": "Not Setup", "used_formatted": "0 B",
            "free_formatted": "0 B", "trashed_formatted": "0 B",
            "used_pct": 0.0, "last_updated": 0, "error": "rclone has no remotes configured",
            "auth_error": false, "rclone_installed": true, "rclone_configured": false,
        });
    }

    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    let qcf = quota_cache_file();
    if !force_refresh
        && let Ok(raw) = fs::read_to_string(&qcf)
        && let Ok(cached) = serde_json::from_str::<Value>(&raw)
        && now - cached.get("cached_at").and_then(|v| v.as_f64()).unwrap_or(0.0) < 600.0
        && let Some(data) = cached.get("data")
    {
        return data.clone();
    }

    let target = format!("{remote}:");
    match Command::new("rclone").args(["about", &target, "--json"]).output() {
        Ok(out) if out.status.success() => {
            if let Ok(data) = serde_json::from_slice::<Value>(&out.stdout) {
                let total = data.get("total").and_then(|v| v.as_u64()).unwrap_or(0);
                let used = data.get("used").and_then(|v| v.as_u64()).unwrap_or(0);
                let free = data.get("free").and_then(|v| v.as_u64()).unwrap_or_else(|| total.saturating_sub(used));
                let trashed = data.get("trashed").and_then(|v| v.as_u64()).unwrap_or(0);
                let used_pct = if total > 0 { ((used as f64 / total as f64) * 1000.0).round() / 10.0 } else { 0.0 };
                let res = json!({
                    "remote": remote, "total": total, "used": used, "free": free, "trashed": trashed,
                    "total_formatted": format_bytes(total), "used_formatted": format_bytes(used),
                    "free_formatted": format_bytes(free), "trashed_formatted": format_bytes(trashed),
                    "used_pct": used_pct, "last_updated": now as u64, "auth_error": false,
                });
                let _ = atomic_write_str(&qcf, &json!({ "cached_at": now, "data": res }).to_string());
                return res;
            }
        }
        _ => {}
    }

    if let Ok(raw) = fs::read_to_string(&qcf)
        && let Ok(cached) = serde_json::from_str::<Value>(&raw)
        && let Some(data) = cached.get("data")
    {
        return data.clone();
    }

    json!({
        "remote": remote, "total": 0, "used": 0, "free": 0, "trashed": 0,
        "total_formatted": "Unknown", "used_formatted": "0 B",
        "free_formatted": "0 B", "trashed_formatted": "0 B",
        "used_pct": 0.0, "last_updated": 0, "error": "Unable to query quota", "auth_error": false,
    })
}

fn check_mount_status(cfg: &Value) -> bool {
    let mp = cfg
        .get("mount_path")
        .and_then(|v| v.as_str())
        .map(ToString::to_string)
        .unwrap_or_else(|| paths::home_dir().join("CloudDrive").to_string_lossy().into_owned());
    let Ok(mounts) = fs::read_to_string("/proc/self/mounts") else {
        return false;
    };
    mounts.lines().any(|l| l.split_whitespace().nth(1) == Some(mp.as_str()))
}

pub fn list_directories(path_str: Option<&str>) -> Value {
    let home = paths::home_dir();
    let mut p = match path_str {
        Some(s) if !s.trim().is_empty() => {
            let expanded = if let Some(rest) = s.strip_prefix("~/") {
                home.join(rest)
            } else {
                PathBuf::from(s)
            };
            fs::canonicalize(expanded).unwrap_or_else(|_| home.clone())
        }
        _ => home.clone(),
    };
    if !p.is_dir() {
        p = home.clone();
    }

    let skip = [".git", "node_modules", "target", "__pycache__", ".cache", "Crashpad", "blob_storage"];
    let mut subdirs = Vec::new();
    if let Ok(rd) = fs::read_dir(&p) {
        let mut dirs: Vec<PathBuf> = rd
            .flatten()
            .filter_map(|e| {
                let path = e.path();
                if path.is_dir() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if !skip.contains(&name.as_str()) {
                        return Some(path);
                    }
                }
                None
            })
            .collect();
        dirs.sort_by_key(|d| d.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase());
        for d in dirs {
            subdirs.push(json!({
                "name": d.file_name().unwrap_or_default().to_string_lossy(),
                "path": d.to_string_lossy(),
            }));
        }
    }

    let mut chain = Vec::new();
    let mut cur: &Path = &p;
    loop {
        chain.push(cur.to_path_buf());
        if let Some(par) = cur.parent() {
            if par == cur {
                break;
            }
            cur = par;
        } else {
            break;
        }
    }
    chain.reverse();
    let breadcrumbs: Vec<Value> = chain
        .iter()
        .map(|node| {
            let lbl = if *node == home {
                "Home".to_string()
            } else {
                node.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "/".to_string())
            };
            json!({ "name": lbl, "path": node.to_string_lossy() })
        })
        .collect();

    json!({
        "current_path": p.to_string_lossy(),
        "parent_path": p.parent().unwrap_or(&p).to_string_lossy(),
        "is_root": p.parent().is_none(),
        "breadcrumbs": breadcrumbs,
        "directories": subdirs,
    })
}

fn get_full_status(cfg: &Value) -> Value {
    let mut state = load_state();
    let r_status = check_rclone_status();
    let quota = get_storage_quota(cfg, &r_status, false);
    let mounted = check_mount_status(cfg);

    let mut is_active = state.get("active").and_then(|v| v.as_bool()).unwrap_or(false);
    if is_active {
        let alive = fs::read_to_string(pid_file())
            .ok()
            .and_then(|s| s.trim().parse::<i32>().ok())
            .is_some_and(pid_is_alive);
        if !alive {
            is_active = false;
            state["active"] = json!(false);
            state["status"] = json!("idle");
            save_state(&state);
        }
    }

    let remote_name = cfg.get("remote").and_then(|v| v.as_str()).unwrap_or("GDrive");
    let remote_root = cfg.get("remote_root").and_then(|v| v.as_str()).unwrap_or("Omarchy");
    let bx = state.get("bytes_transferred").and_then(|v| v.as_u64()).unwrap_or(0);
    let bt = state.get("bytes_total").and_then(|v| v.as_u64()).unwrap_or(0);
    let ubt = state.get("upload_bytes_total").and_then(|v| v.as_u64()).unwrap_or(bt);
    let ubd = state.get("upload_bytes_done").and_then(|v| v.as_u64()).unwrap_or(bx);

    let mut map = serde_json::Map::new();
    let mut ins = |k: &str, v: Value| {
        map.insert(k.to_string(), v);
    };
    ins("active", json!(is_active));
    ins("status", state.get("status").cloned().unwrap_or(json!("idle")));
    ins("message", state.get("message").cloned().unwrap_or(json!("Idle")));
    ins("current_file", state.get("current_file").cloned().unwrap_or(json!("")));
    ins("speed", state.get("speed").cloned().unwrap_or(json!("0 B/s")));
    ins("bytes_transferred", json!(bx));
    ins("bytes_total", json!(bt));
    ins("bytes_transferred_formatted", json!(format_bytes(bx)));
    ins("bytes_total_formatted", json!(format_bytes(bt)));
    ins("upload_bytes_total", json!(ubt));
    ins("upload_bytes_done", json!(ubd));
    ins("upload_bytes_total_formatted", json!(format_bytes(ubt)));
    ins("upload_bytes_done_formatted", json!(format_bytes(ubd)));
    ins("upload_files_total", state.get("upload_files_total").cloned().unwrap_or(json!(0)));
    ins("upload_files_done", state.get("upload_files_done").cloned().unwrap_or(json!(0)));
    ins("progress_pct", state.get("progress_pct").cloned().unwrap_or(json!(0.0)));
    ins("eta_formatted", state.get("eta_formatted").cloned().unwrap_or(json!("0s")));
    ins("active_transfers", state.get("active_transfers").cloned().unwrap_or(json!([])));
    ins("recent_logs", state.get("recent_logs").cloned().unwrap_or(json!([])));
    ins("last_sync_time", state.get("last_sync_time").cloned().unwrap_or(json!(0)));
    ins("last_sync_status", state.get("last_sync_status").cloned().unwrap_or(json!("none")));
    ins("last_verified_time", state.get("last_verified_time").cloned().unwrap_or(json!(0)));
    ins("coverage_files", state.get("coverage_files").cloned().unwrap_or(json!(0)));
    ins("coverage_bytes", state.get("coverage_bytes").cloned().unwrap_or(json!(0)));
    ins("coverage_errors", state.get("coverage_errors").cloned().unwrap_or(json!(0)));
    ins("coverage_excluded", state.get("coverage_excluded").cloned().unwrap_or(json!(0)));
    ins("storage", quota);
    ins("remotes", r_status.get("remotes").cloned().unwrap_or(json!([])));
    ins("selected_remote", json!(remote_name));
    ins("remote_root", json!(remote_root));
    ins("remote_full_path", json!(format!("{remote_name}:{remote_root}/")));
    ins("mounted", json!(mounted));
    ins("mount_path", cfg.get("mount_path").cloned().unwrap_or_else(|| json!(paths::home_dir().join("CloudDrive").to_string_lossy())));
    ins("folders", cfg.get("folders").cloned().unwrap_or(json!([])));
    ins("exclude_patterns", cfg.get("exclude_patterns").cloned().unwrap_or(json!([])));
    ins("transfers", cfg.get("transfers").cloned().unwrap_or(json!(4)));
    ins("bwlimit", cfg.get("bwlimit").cloned().unwrap_or(json!("0")));
    ins("auto_sync_interval_hours", cfg.get("auto_sync_interval_hours").cloned().unwrap_or(json!(0)));
    ins("rclone_installed", r_status["installed"].clone());
    ins("rclone_configured", r_status["configured"].clone());
    ins("rclone_status", r_status["status"].clone());
    ins("rclone_message", r_status["message"].clone());
    Value::Object(map)
}

pub fn run(args: &[String]) -> i32 {
    let cmd = args.first().map(String::as_str).unwrap_or("status");
    match cmd {
        "status" | "--status" | "status-json" | "--json" => {
            let Ok(cfg) = load_config(false) else {
                println!("{}", json!({ "success": false, "error": "Cloud Sync configuration is invalid" }));
                return 1;
            };
            println!("{}", serde_json::to_string_pretty(&get_full_status(&cfg)).unwrap_or_default());
            0
        }
        "check" => crate::backup_check::run(&args[1..]),
        "list-dirs" | "ls-dirs" | "browse" => {
            let res = list_directories(args.get(1).map(String::as_str));
            println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
            0
        }
        "refresh-storage" => {
            let Ok(cfg) = load_config(false) else {
                return 1;
            };
            let rs = check_rclone_status();
            println!(
                "{}",
                serde_json::to_string_pretty(&get_storage_quota(&cfg, &rs, true)).unwrap_or_default()
            );
            0
        }
        "set-remote" if args.len() > 1 => {
            let Ok(mut cfg) = load_config(false) else {
                return 1;
            };
            cfg["remote"] = json!(args[1]);
            save_config(&cfg);
            let rs = check_rclone_status();
            let _ = get_storage_quota(&cfg, &rs, true);
            println!("{}", json!({ "success": true, "remote": args[1] }));
            0
        }
        "set-remote-root" if args.len() > 1 => {
            let Ok(mut cfg) = load_config(false) else {
                return 1;
            };
            cfg["remote_root"] = json!(args[1]);
            save_config(&cfg);
            println!("{}", json!({ "success": true, "remote_root": args[1] }));
            0
        }
        "set-schedule" if args.len() > 1 => {
            let Ok(mut cfg) = load_config(false) else {
                return 1;
            };
            let iv: i64 = args[1].parse().unwrap_or(0);
            cfg["auto_sync_interval_hours"] = json!(iv);
            save_config(&cfg);
            println!("{}", json!({ "success": true, "interval": iv }));
            0
        }
        "set-transfers" | "set-concurrency" if args.len() > 1 => {
            if let Ok(cnt) = args[1].parse::<u64>()
                && [4, 8, 16, 24, 32, 64].contains(&cnt)
                && let Ok(mut cfg) = load_config(false)
            {
                cfg["transfers"] = json!(cnt);
                save_config(&cfg);
                println!("{}", json!({ "success": true, "transfers": cnt }));
                return 0;
            }
            println!("{}", json!({ "success": false, "error": "Invalid transfers count" }));
            0
        }
        "clear-logs" => {
            let mut st = load_state();
            st["recent_logs"] = json!([]);
            save_state(&st);
            println!("{}", json!({ "success": true }));
            0
        }
        _ => {
            let legacy = paths::home_dir().join(LEGACY_CLOUD_SYNC);
            if legacy.exists() {
                let err = Command::new(legacy).args(args).exec();
                eprintln!("Failed to exec legacy cloud-sync: {err}");
                return 1;
            }
            eprintln!("Legacy omarchy-cloud-sync handler not found at ~/.local/share/omarchy-legacy-backup/bin/omarchy-cloud-sync");
            1
        }
    }
}
