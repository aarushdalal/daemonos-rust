use crate::storage::{
    cas_get_bytes, create_snapshot, get_snapshot, log_event, sha256_hex, StoragePaths,
};
use omarchy_core::io::atomic_write_bytes;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

pub fn create_emergency_snapshot(p: &StoragePaths, reason: &str) -> anyhow::Result<Value> {
    log_event(
        p,
        "emergency_snapshot",
        &format!("Creating emergency backup: {reason}"),
        "INFO",
    );
    create_snapshot(
        p,
        Some(&format!("Emergency Pre-Restore: {reason}")),
        "emergency",
        &["Emergency".to_string(), "Pre-Restore".to_string()],
        &format!("Automatic safety baseline created immediately before restoring: {reason}"),
        true,
    )
}

fn verify_file_hash(path: &Path, expected_hash: &str) -> bool {
    fs::read(path)
        .map(|bytes| sha256_hex(&bytes) == expected_hash)
        .unwrap_or(false)
}

fn restore_file_content(
    p: &StoragePaths,
    rel_path: &str,
    expected_hash: &str,
    mode_str: Option<&str>,
) -> Result<(), String> {
    let target = p.home.join(rel_path);
    let data = cas_get_bytes(p, expected_hash).map_err(|e| e.to_string())?;
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    atomic_write_bytes(&target, &data, None).map_err(|e| e.to_string())?;
    if let Some(ms) = mode_str {
        let clean = ms.strip_prefix("0o").unwrap_or(ms);
        if let Ok(mode) = u32::from_str_radix(clean, 8) {
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(mode));
        }
    }
    if !verify_file_hash(&target, expected_hash) {
        return Err("SHA-256 verification failed after write".into());
    }
    Ok(())
}

fn notify_system_components(p: &StoragePaths, restored_paths: &[String]) {
    let hypr_changed = restored_paths.iter().any(|r| r.contains("config/hypr"));
    let shell_changed = restored_paths
        .iter()
        .any(|r| r.contains("config/omarchy/shell.json") || r.contains("config/omarchy/plugins"));

    if hypr_changed
        && Command::new("hyprctl")
            .arg("reload")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    {
        log_event(p, "reload", "Triggered hyprctl reload after restore", "INFO");
    }

    if shell_changed {
        let _ = Command::new("omarchy-shell")
            .args(["shell", "reloadConfig"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("omarchy-shell")
            .args(["shell", "rescanPlugins"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        log_event(p, "reload", "Triggered omarchy-shell reload after restore", "INFO");
    }
}

pub fn restore_snapshot(
    p: &StoragePaths,
    snapshot_id: &str,
    selected_file: Option<&str>,
    category: Option<&str>,
) -> Value {
    let Some(snap) = get_snapshot(p, snapshot_id) else {
        return json!({
            "success": false,
            "error": format!("Snapshot {snapshot_id} does not exist"),
            "emergencySnapshotId": Value::Null,
            "restoredFiles": [],
            "failedFiles": [],
        });
    };

    let snap_name = snap
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(snapshot_id);
    let emergency_id = create_emergency_snapshot(p, &format!("Restoring from {snap_name} ({snapshot_id})"))
        .ok()
        .and_then(|v| v.get("id").and_then(|id| id.as_str()).map(ToString::to_string))
        .unwrap_or_default();

    let Some(all_files) = snap.get("files").and_then(|v| v.as_object()) else {
        return json!({
            "success": false,
            "error": "No matching files selected for restoration",
            "emergencySnapshotId": emergency_id,
            "restoredFiles": [],
            "failedFiles": [],
        });
    };

    let mut to_restore = Vec::new();
    for (rel, meta) in all_files {
        if let Some(sf) = selected_file
            && rel != sf
        {
            continue;
        }
        if let Some(cat) = category
            && meta.get("category").and_then(|v| v.as_str()) != Some(cat)
        {
            continue;
        }
        to_restore.push((rel.clone(), meta));
    }

    if to_restore.is_empty() {
        return json!({
            "success": false,
            "error": "No matching files selected for restoration",
            "emergencySnapshotId": emergency_id,
            "restoredFiles": [],
            "failedFiles": [],
        });
    }

    let mut restored = Vec::new();
    let mut failed = Vec::new();
    for (rel, meta) in to_restore {
        let hash = meta.get("hash").and_then(|v| v.as_str()).unwrap_or("");
        let mode = meta.get("mode").and_then(|v| v.as_str());
        match restore_file_content(p, &rel, hash, mode) {
            Ok(()) => restored.push(rel),
            Err(err) => failed.push(json!({ "file": rel, "error": err })),
        }
    }

    if !restored.is_empty() {
        notify_system_components(p, &restored);
    }

    let success = failed.is_empty();
    log_event(
        p,
        "restore",
        &format!(
            "Restored {} files from {snapshot_id} (Failed: {}, Emergency: {emergency_id})",
            restored.len(),
            failed.len()
        ),
        "INFO",
    );

    json!({
        "success": success,
        "targetSnapshotId": snapshot_id,
        "targetSnapshotName": snap_name,
        "emergencySnapshotId": emergency_id,
        "restoredFiles": restored,
        "failedFiles": failed,
        "totalRestored": restored.len(),
        "totalFailed": failed.len(),
    })
}
