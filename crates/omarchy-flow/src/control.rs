use crate::policy::{Engine, PROFILES, TIERS};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

pub const RYZEN_SOCK: &str = "/run/ryzen-power.sock";

pub fn compute_target_watts(tier: &str, profile: &str, on_ac: bool) -> i64 {
    let max_w: Option<i64> = match (tier, on_ac) {
        ("quiet", true) => Some(15),
        ("quiet", false) => Some(12),
        ("standard", true) => Some(20),
        ("standard", false) => Some(16),
        ("extreme", true) => Some(25),
        ("extreme", false) => Some(22),
        _ => None,
    };
    let pct: Option<i64> = match profile {
        "power-saver" => Some(50),
        "balanced" => Some(75),
        "performance" => Some(100),
        _ => None,
    };
    match (max_w, pct) {
        (Some(w), Some(p)) => ((w as f64) * (p as f64 / 100.0)).round() as i64,
        _ => 0,
    }
}

pub fn has_ryzen_socket() -> bool {
    Path::new(RYZEN_SOCK).exists()
}

pub fn request(command: &str) -> Result<Value, String> {
    let mut stream = UnixStream::connect(RYZEN_SOCK).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    stream
        .write_all(command.as_bytes())
        .map_err(|e| e.to_string())?;

    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    while raw.len() <= 16384 {
        let n = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..n]);
    }
    if raw.len() > 16384 {
        return Err("Power owner response too large".into());
    }
    let status: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    if status.get("status").and_then(|v| v.as_str()) != Some("ok") {
        return Err("Power owner rejected request".into());
    }
    Ok(status)
}

fn state_pair(status: &Value) -> Result<(String, String), String> {
    let t = status.get("tier").and_then(|v| v.as_str()).unwrap_or("");
    let p = status.get("profile").and_then(|v| v.as_str()).unwrap_or("");
    if !TIERS.contains(&t) || !PROFILES.contains(&p) {
        return Err("Power owner state unavailable".into());
    }
    Ok((t.to_string(), p.to_string()))
}

pub struct Actuator {
    retry_after: f64,
}

impl Actuator {
    pub fn new() -> Self {
        Self { retry_after: 0.0 }
    }

    pub fn read_profile() -> Result<String, String> {
        let out = Command::new("powerprofilesctl")
            .arg("get")
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err("powerprofilesctl get failed".into());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    pub fn write_profile(profile: &str) -> Result<(), String> {
        let st = Command::new("powerprofilesctl")
            .args(["set", profile])
            .status()
            .map_err(|e| e.to_string())?;
        if !st.success() {
            return Err("powerprofilesctl set failed".into());
        }
        Ok(())
    }

    pub fn apply(&mut self, engine: &mut Engine, mut decision: Value, now: f64) -> Result<Value, String> {
        let cur_tier = decision["current"]["tier"].as_str().unwrap_or("").to_string();
        let cur_prof = decision["current"]["profile"].as_str().unwrap_or("").to_string();
        let rec_tier = decision["recommended"]["tier"].as_str().unwrap_or("").to_string();
        let rec_prof = decision["recommended"]["profile"].as_str().unwrap_or("").to_string();
        let current = (cur_tier.clone(), cur_prof.clone());
        let target = (rec_tier.clone(), rec_prof.clone());

        if let Some(obj) = decision.as_object_mut() {
            obj.insert("mode".into(), json!("automatic"));
            obj.insert("applied".into(), json!(false));
        }

        if decision["manual_override"].as_bool().unwrap_or(false)
            || current == target
            || now < self.retry_after
        {
            return Ok(decision);
        }

        if !TIERS.contains(&target.0.as_str()) || !PROFILES.contains(&target.1.as_str()) {
            return Err("Invalid recommendation".into());
        }

        let res: Result<(), String> = (|| {
            if has_ryzen_socket() {
                let mut observed = state_pair(&request("STATUS")?)?;
                if observed != current || Self::read_profile()? != current.1 {
                    if let Some(arr) = decision["reasons"].as_array_mut() {
                        arr.push(json!("external change before apply; wait for next sample"));
                    }
                    return Ok(());
                }

                let mut latest: Option<Value> = None;
                let steps = [("SET_TIER", target.0.as_str(), 0usize), ("SET_PROFILE", target.1.as_str(), 1usize)];
                for (command, wanted, idx) in steps {
                    let cur_val = if idx == 0 {
                        observed.0.as_str()
                    } else {
                        observed.1.as_str()
                    };
                    if cur_val == wanted {
                        continue;
                    }
                    let st = request("STATUS")?;
                    let on_ac_true = st.get("on_ac").and_then(|v| v.as_bool()) == Some(true);
                    if state_pair(&st)? != observed
                        || Self::read_profile()? != observed.1
                        || (target.0 == "extreme" && !on_ac_true)
                    {
                        if let Some(arr) = decision["reasons"].as_array_mut() {
                            arr.push(json!("state/source changed during apply; user state preserved"));
                        }
                        latest = Some(st);
                        break;
                    }
                    latest = Some(st);
                    request(&format!("{command}:{wanted}"))?;
                    let mut expected = observed.clone();
                    if idx == 0 {
                        expected.0 = wanted.to_string();
                    } else {
                        expected.1 = wanted.to_string();
                    }
                    let actual = state_pair(&request("STATUS")?)?;
                    if actual != expected || Self::read_profile()? != actual.1 {
                        return Err("Power setting read-back mismatch".into());
                    }
                    engine.acknowledge_applied(&actual.0, &actual.1)?;
                    observed = actual;
                }

                decision["applied"] = json!(observed == target);
                decision["verified_current"] = json!({ "tier": observed.0, "profile": observed.1 });
                if let Some(st) = latest {
                    let on_ac = st.get("on_ac").and_then(|v| v.as_bool()).unwrap_or(true);
                    decision["target_watts"] = json!(compute_target_watts(&observed.0, &observed.1, on_ac));
                }
            } else {
                let wanted = target.1.as_str();
                if Self::read_profile()? != wanted {
                    Self::write_profile(wanted)?;
                    let actual_prof = Self::read_profile()?;
                    if actual_prof != wanted {
                        return Err("Powerprofilesctl setting read-back mismatch".into());
                    }
                    engine.acknowledge_applied(&target.0, &actual_prof)?;
                }
                decision["applied"] = json!(true);
                decision["verified_current"] = json!({ "tier": target.0, "profile": target.1 });
                decision["backend"] = json!("powerprofilesctl");
            }
            Ok(())
        })();

        if res.is_err() {
            self.retry_after = now + 10.0;
            decision["apply_error"] = json!("Power change failed verification; retry delayed");
        }
        Ok(decision)
    }
}
