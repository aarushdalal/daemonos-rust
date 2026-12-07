use chrono::Local;
use omarchy_core::io::atomic_write_str;
use omarchy_core::paths;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const LEGACY_STUDY_FOCUS: &str = ".local/share/omarchy-legacy-backup/bin/omarchy-study-focus";

fn config_dir() -> PathBuf {
    paths::home_dir().join(".config/omarchy")
}

fn config_file() -> PathBuf {
    config_dir().join("study-mode.json")
}

fn state_file() -> PathBuf {
    paths::xdg_runtime_dir().join("omarchy-study-mode/state.json")
}

fn notify(headline: &str, desc: &str, glyph: &str) {
    let _ = Command::new("omarchy-notification-send")
        .args(["-g", glyph, "-t", "3000", headline, desc])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn load_config() -> Value {
    let cf = config_file();
    fs::read_to_string(cf)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({}))
}

fn save_config(cfg: &Value) {
    let cf = config_file();
    if let Ok(txt) = serde_json::to_string_pretty(cfg) {
        let _ = atomic_write_str(&cf, &txt);
    }
}

fn format_remaining(secs: i64) -> String {
    let s = secs.max(0);
    let m = s / 60;
    let rem = s % 60;
    format!("{m:02}:{rem:02}")
}

fn normalize_domain(raw: &str) -> String {
    let s = raw.trim().to_ascii_lowercase();
    let s = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(&s);
    let s = s.split('/').next().unwrap_or(s);
    s.strip_prefix("www.").unwrap_or(s).to_string()
}

fn push_unique_array(cfg: &mut Value, key: &str, item: String) {
    let arr = cfg
        .as_object_mut()
        .and_then(|o| o.entry(key).or_insert_with(|| json!([])).as_array_mut());
    if let Some(a) = arr
        && !a.iter().any(|v| v.as_str() == Some(item.as_str()))
    {
        a.push(json!(item));
    }
}

fn remove_from_array(cfg: &mut Value, key: &str, item: &str) {
    if let Some(a) = cfg.get_mut(key).and_then(|v| v.as_array_mut()) {
        a.retain(|v| v.as_str() != Some(item));
    }
}

pub fn run(args: &[String]) -> i32 {
    let cmd = args.first().map(String::as_str).unwrap_or("menu");
    match cmd {
        "status" => {
            let now = Local::now().timestamp() as f64;
            let state: Option<Value> = fs::read_to_string(state_file())
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok());
            if let Some(st) = state
                && st.get("active").and_then(|v| v.as_bool()) == Some(true)
                && let Some(ends) = st.get("ends_at").and_then(|v| v.as_f64())
                && ends > now
            {
                let rem = format_remaining((ends - now) as i64);
                let lbl = st.get("label").and_then(|v| v.as_str()).unwrap_or("Focus");
                println!("Active: {lbl} ({rem} remaining)");
            } else {
                println!("Inactive");
            }
            0
        }
        "toggle-strict" => {
            let mut cfg = load_config();
            let cur = cfg
                .get("strict_website_whitelist")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            cfg["strict_website_whitelist"] = json!(!cur);
            save_config(&cfg);
            let ns = if !cur { "STRICT" } else { "STANDARD" };
            notify("Website Filter Mode", &format!("Mode set to: {ns}"), "svg:lock");
            0
        }
        "toggle-sound" => {
            let mut cfg = load_config();
            let cur = cfg.get("sound_alerts").and_then(|v| v.as_bool()).unwrap_or(true);
            cfg["sound_alerts"] = json!(!cur);
            save_config(&cfg);
            let ns = if !cur { "Enabled" } else { "Disabled" };
            notify("Sound Alerts", &format!("Sound chimes are now {ns}."), "󰂚");
            0
        }
        "reset-stats" => {
            let stats_file = config_dir().join("study-stats.json");
            let today = Local::now().format("%Y-%m-%d").to_string();
            let mut stats: Value = fs::read_to_string(&stats_file)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_else(|| json!({}));
            stats[&today] = json!({ "minutes": 0, "sessions": 0 });
            if let Ok(txt) = serde_json::to_string_pretty(&stats) {
                let _ = atomic_write_str(&stats_file, &txt);
            }
            notify("Stats Reset", "Today's focus time and sprints reset.", "󰄬");
            0
        }
        "allow" if args.len() > 1 => {
            let mut cfg = load_config();
            let pat = args[1].trim().to_ascii_lowercase();
            push_unique_array(&mut cfg, "allowed_apps", pat.clone());
            save_config(&cfg);
            notify("Study Whitelist", &format!("Allowed app: {pat}"), "󰄬");
            0
        }
        "disallow" if args.len() > 1 => {
            let mut cfg = load_config();
            let pat = args[1].trim().to_ascii_lowercase();
            remove_from_array(&mut cfg, "allowed_apps", &pat);
            save_config(&cfg);
            0
        }
        "allow-site" | "allow-domain" if args.len() > 1 => {
            let mut cfg = load_config();
            let dom = normalize_domain(&args[1]);
            push_unique_array(&mut cfg, "allowed_domains", dom.clone());
            remove_from_array(&mut cfg, "blocked_domains", &dom);
            save_config(&cfg);
            notify("Permitted Site", &format!("Allowed site: {dom}"), "󰄬");
            0
        }
        "disallow-site" | "disallow-domain" if args.len() > 1 => {
            let mut cfg = load_config();
            let dom = normalize_domain(&args[1]);
            remove_from_array(&mut cfg, "allowed_domains", &dom);
            save_config(&cfg);
            0
        }
        "block-domain" if args.len() > 1 => {
            let mut cfg = load_config();
            let dom = normalize_domain(&args[1]);
            push_unique_array(&mut cfg, "blocked_domains", dom.clone());
            remove_from_array(&mut cfg, "allowed_domains", &dom);
            save_config(&cfg);
            notify("Blocked Site", &format!("Restricted site: {dom}"), "󰅖");
            0
        }
        "unblock-domain" if args.len() > 1 => {
            let mut cfg = load_config();
            let dom = normalize_domain(&args[1]);
            remove_from_array(&mut cfg, "blocked_domains", &dom);
            save_config(&cfg);
            0
        }
        "help" | "--help" | "-h" => {
            println!(
                "Usage: omarchy-study-focus [command]\n\nCommands:\n  menu | start <min> [tag] | break <min> [tag] | stop | status\n  allow-current | allow <pattern> | disallow <pattern>\n  allow-site <domain> | disallow-site <domain> | block-domain <domain> | unblock-domain <domain>"
            );
            0
        }
        _ => {
            let legacy = paths::home_dir().join(LEGACY_STUDY_FOCUS);
            if legacy.exists() {
                let err = Command::new(legacy).args(args).exec();
                eprintln!("Failed to exec legacy study-focus: {err}");
                return 1;
            }
            eprintln!("Legacy omarchy-study-focus handler not found");
            1
        }
    }
}
