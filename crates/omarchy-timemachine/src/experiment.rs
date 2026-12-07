use crate::diff_engine::compare_snapshots;
use crate::restore::restore_snapshot;
use crate::storage::{create_snapshot, get_snapshot, log_event, StoragePaths};
use chrono::Local;
use omarchy_core::io::atomic_write_bytes;
use serde_json::{json, Value};
use std::fs;

pub fn get_experiment_state(p: &StoragePaths) -> Value {
    p.ensure_dirs();
    fs::read_to_string(&p.experiment_file)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({ "active": false }))
}

fn save_experiment_state(p: &StoragePaths, state: &Value) {
    p.ensure_dirs();
    if let Ok(txt) = serde_json::to_string_pretty(state) {
        let _ = atomic_write_bytes(&p.experiment_file, txt.as_bytes(), None);
    }
}

pub fn start_experiment(p: &StoragePaths, name: Option<&str>) -> Value {
    let cur = get_experiment_state(p);
    if cur.get("active").and_then(|v| v.as_bool()).unwrap_or(false) {
        let active_name = cur.get("name").and_then(|v| v.as_str()).unwrap_or("");
        return json!({
            "success": false,
            "error": format!("An experiment '{active_name}' is already active."),
            "state": cur,
        });
    }

    let now = Local::now();
    let exp_name = match name {
        Some(n) if !n.trim().is_empty() => n.to_string(),
        _ => format!("Experiment ({})", now.format("%b %d, %H:%M")),
    };

    let Ok(base) = create_snapshot(
        p,
        Some(&format!("Baseline: {exp_name}")),
        "experiment-base",
        &["Experiment Base".into(), "Safe Point".into()],
        &format!("Automatic safety baseline created for experiment: {exp_name}"),
        false,
    ) else {
        return json!({ "success": false, "error": "Failed to create baseline snapshot" });
    };

    let base_id = base["id"].as_str().unwrap_or("").to_string();
    let state = json!({
        "active": true,
        "name": exp_name,
        "baseSnapshotId": base_id,
        "baseSnapshotName": base["name"],
        "startedAt": now.timestamp(),
        "startedIso": now.format("%Y-%m-%dT%H:%M:%S%.6f").to_string(),
    });
    save_experiment_state(p, &state);
    log_event(
        p,
        "experiment_start",
        &format!("Started experiment '{exp_name}' with baseline {base_id}"),
        "INFO",
    );
    json!({ "success": true, "state": state })
}

pub fn get_experiment_status(p: &StoragePaths) -> Value {
    let st = get_experiment_state(p);
    if !st.get("active").and_then(|v| v.as_bool()).unwrap_or(false) {
        return json!({ "active": false });
    }
    let base_id = st.get("baseSnapshotId").and_then(|v| v.as_str()).unwrap_or("");
    let Some(base_snap) = get_snapshot(p, base_id) else {
        save_experiment_state(p, &json!({ "active": false }));
        return json!({ "active": false, "error": "Baseline snapshot could not be loaded" });
    };
    let cmp = compare_snapshots(p, Some(&base_snap), None);
    let now_ts = Local::now().timestamp();
    let started = st.get("startedAt").and_then(|v| v.as_i64()).unwrap_or(now_ts);
    json!({
        "active": true,
        "name": st.get("name").cloned().unwrap_or(json!("Active Experiment")),
        "baseSnapshotId": base_id,
        "startedAt": started,
        "startedIso": st.get("startedIso").cloned().unwrap_or(json!("")),
        "durationSeconds": now_ts - started,
        "summary": cmp["summary"],
        "filesChanged": cmp["filesChanged"],
    })
}

pub fn keep_experiment(p: &StoragePaths, name: Option<&str>) -> Value {
    let st = get_experiment_state(p);
    if !st.get("active").and_then(|v| v.as_bool()).unwrap_or(false) {
        return json!({ "success": false, "error": "No experiment is currently active" });
    }
    let exp_name = st.get("name").and_then(|v| v.as_str()).unwrap_or("Experiment");
    let kept_name = match name {
        Some(n) if !n.trim().is_empty() => n.to_string(),
        _ => format!("Kept: {exp_name}"),
    };
    let started_iso = st.get("startedIso").and_then(|v| v.as_str()).unwrap_or("");
    let Ok(snap) = create_snapshot(
        p,
        Some(&kept_name),
        "manual",
        &["Experiment Kept".into(), "Stable".into()],
        &format!("Experimental changes kept from experiment '{exp_name}' (started at {started_iso})"),
        false,
    ) else {
        return json!({ "success": false, "error": "Failed to create kept snapshot" });
    };
    save_experiment_state(p, &json!({ "active": false }));
    let snap_id = snap["id"].as_str().unwrap_or("").to_string();
    log_event(
        p,
        "experiment_keep",
        &format!("Kept changes from experiment '{exp_name}', saved as {snap_id}"),
        "INFO",
    );
    json!({ "success": true, "snapshotId": snap_id, "name": snap["name"] })
}

pub fn revert_experiment(p: &StoragePaths) -> Value {
    let st = get_experiment_state(p);
    if !st.get("active").and_then(|v| v.as_bool()).unwrap_or(false) {
        return json!({ "success": false, "error": "No experiment is currently active" });
    }
    let base_id = st.get("baseSnapshotId").and_then(|v| v.as_str()).unwrap_or("");
    let exp_name = st.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let res = restore_snapshot(p, base_id, None, None);
    if res.get("success").and_then(|v| v.as_bool()).unwrap_or(false) {
        save_experiment_state(p, &json!({ "active": false }));
        log_event(
            p,
            "experiment_revert",
            &format!("Reverted experiment '{exp_name}' back to {base_id}"),
            "INFO",
        );
    } else {
        let err = res.get("error").and_then(|v| v.as_str()).unwrap_or("");
        log_event(
            p,
            "experiment_revert_failed",
            &format!("Failed to revert experiment '{exp_name}': {err}"),
            "ERROR",
        );
    }
    res
}
