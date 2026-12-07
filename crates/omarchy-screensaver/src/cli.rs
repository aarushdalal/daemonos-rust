use crate::app::cleanup_stay_awake;
use crate::catalog::{available_modes, MODES, THEMES};
use crate::config::{Config, DEFAULT_CONFIG_TOML};
use omarchy_core::io::{atomic_write_str, pid_is_alive, FileLock};
use omarchy_core::paths;
use std::fs;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SELECT_DOC: &str = r#"omarchy-screensaver-select: Query and manage Omarchy Screensaver configuration and state.

Usage:
  omarchy-screensaver-select mode [NAME]           # Get or set active visual mode
  omarchy-screensaver-select is-mode NAME          # Exit 0 if active mode == NAME, 1 otherwise
  omarchy-screensaver-select theme [NAME]         # Get or set color theme
  omarchy-screensaver-select is-theme NAME        # Exit 0 if active theme == NAME, 1 otherwise
  omarchy-screensaver-select rotation [STATE]     # Get or toggle/set auto-rotation
  omarchy-screensaver-select is-rotation          # Exit 0 if rotation is true, 1 otherwise
  omarchy-screensaver-select preview [MODE] [SEC] # Preview active or chosen mode
  omarchy-screensaver-select status               # Display detailed status summary
  omarchy-screensaver-select list-modes           # List all available modes
  omarchy-screensaver-select list-themes          # List all available themes"#;

fn ensure_config_file() -> PathBuf {
    let cfg_path = Config::config_file();
    if !cfg_path.exists() {
        if let Some(parent) = cfg_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = atomic_write_str(&cfg_path, DEFAULT_CONFIG_TOML);
    }
    cfg_path
}

fn update_toml_key(section_key: &str, new_line_val: &str) -> bool {
    let cfg_path = ensure_config_file();
    let Ok(content) = fs::read_to_string(&cfg_path) else {
        return false;
    };
    let mut updated = false;
    let mut out = String::with_capacity(content.len() + 32);
    for line in content.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if let Some(after_key) = trimmed.strip_prefix(section_key) {
            let after_ws = after_key.trim_start();
            if after_ws.starts_with('=') {
                let indent_len = line.len() - trimmed.len();
                let indent = &line[..indent_len];
                let trailing_nl = if line.ends_with('\n') { "\n" } else { "" };
                out.push_str(&format!("{indent}{section_key} = {new_line_val}{trailing_nl}"));
                updated = true;
                continue;
            }
        }
        out.push_str(line);
    }
    if !updated {
        return false;
    }
    atomic_write_str(&cfg_path, &out).is_ok()
}

fn notify(glyph: &str, title: &str, message: &str) {
    if let Some(bin) = which_bin("omarchy-notification-send") {
        let _ = Command::new(bin)
            .args(["-g", glyph, title, message])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    } else if let Some(bin) = which_bin("notify-send") {
        let _ = Command::new(bin)
            .args([title, message])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn refresh_omarchy_menu() {
    if let Some(bin) = which_bin("omarchy-menu") {
        let _ = Command::new(bin)
            .arg("refresh")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    } else if let Some(bin) = which_bin("omarchy") {
        let _ = Command::new(bin)
            .args(["menu", "refresh"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

pub fn which_bin(name: &str) -> Option<PathBuf> {
    let local = paths::home_dir().join(".local/bin").join(name);
    if local.exists() {
        return Some(local);
    }
    let path_env = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_env) {
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn title_case(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(f) => f.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
    }
}

pub fn run_select(args: &[String]) -> i32 {
    if args.is_empty() {
        println!("{SELECT_DOC}");
        return 0;
    }
    let sub = args[0].to_ascii_lowercase();
    let rest = &args[1..];
    ensure_config_file();
    let cfg = Config::load(None);
    let valid_modes = available_modes();

    match sub.as_str() {
        "mode" | "set-mode" | "get-mode" => {
            if rest.is_empty() {
                println!("{}", cfg.mode);
                return 0;
            }
            let mode = rest[0].trim().to_ascii_lowercase();
            if !valid_modes.contains(&mode.as_str()) {
                eprintln!(
                    "Error: Invalid mode '{mode}'. Choose from: {}",
                    valid_modes.join(", ")
                );
                return 1;
            }
            if update_toml_key("mode", &format!("\"{mode}\"")) {
                println!("Screensaver mode set to: {mode}");
                notify(
                    "󱄄",
                    "Screensaver Mode",
                    &format!("Active visual mode set to: {}", title_case(&mode)),
                );
                refresh_omarchy_menu();
                0
            } else {
                eprintln!("Error: Could not update mode in config.toml");
                1
            }
        }
        "is-mode" => {
            let Some(target) = rest.first() else {
                return 1;
            };
            if cfg.mode == target.trim().to_ascii_lowercase() {
                0
            } else {
                1
            }
        }
        "theme" | "set-theme" | "get-theme" => {
            if rest.is_empty() {
                println!("{}", cfg.theme);
                return 0;
            }
            let theme = rest[0].trim().to_ascii_lowercase();
            let mut available: Vec<String> = THEMES.iter().map(|t| t.key.to_string()).collect();
            if let Ok(entries) = fs::read_dir(Config::themes_dir()) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("toml") {
                        if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                            if !available.iter().any(|a| a == stem) {
                                available.push(stem.to_string());
                            }
                        }
                    }
                }
            }
            if !available.iter().any(|t| t == &theme) {
                eprintln!(
                    "Error: Invalid theme '{theme}'. Available: {}",
                    available.join(", ")
                );
                return 1;
            }
            if update_toml_key("theme", &format!("\"{theme}\"")) {
                println!("Screensaver theme set to: {theme}");
                notify(
                    "󰏘",
                    "Screensaver Theme",
                    &format!("Active color palette set to: {}", title_case(&theme)),
                );
                refresh_omarchy_menu();
                0
            } else {
                eprintln!("Error: Could not update theme in config.toml");
                1
            }
        }
        "is-theme" => {
            let Some(target) = rest.first() else {
                return 1;
            };
            if cfg.theme == target.trim().to_ascii_lowercase() {
                0
            } else {
                1
            }
        }
        "rotation" | "toggle-rotation" | "rot" => {
            let arg = rest.first().map(|s| s.to_ascii_lowercase());
            let new_val = match arg.as_deref() {
                None | Some("toggle") | Some("t") => !cfg.rotation,
                Some("true" | "1" | "on" | "yes" | "enable") => true,
                Some("false" | "0" | "off" | "no" | "disable") => false,
                Some("get") => {
                    println!("{}", if cfg.rotation { "enabled" } else { "disabled" });
                    return 0;
                }
                _ => {
                    eprintln!("Usage: omarchy-screensaver-select rotation [toggle|on|off|get]");
                    return 1;
                }
            };
            if update_toml_key("rotation", if new_val { "true" } else { "false" }) {
                let status_str = if new_val { "Enabled" } else { "Disabled" };
                println!("Screensaver auto-rotation: {status_str}");
                notify(
                    "󰑖",
                    "Screensaver Rotation",
                    &format!("Auto-rotation is now {status_str}"),
                );
                refresh_omarchy_menu();
                0
            } else {
                eprintln!("Error: Could not update rotation in config.toml");
                1
            }
        }
        "is-rotation" => {
            if cfg.rotation {
                0
            } else {
                1
            }
        }
        "preview" => {
            let mode = rest.first().cloned().unwrap_or(cfg.mode);
            let dur = rest.get(1).cloned().unwrap_or_else(|| "5".to_string());
            run_preview(&[mode, dur])
        }
        "status" | "info" => {
            let rot = if cfg.rotation { "Enabled" } else { "Disabled" };
            let sync = if cfg.theme == "auto" {
                "(System Theme Sync)"
            } else {
                ""
            };
            println!("Omarchy Screensaver Status");
            println!("  • Active Mode:    {}", title_case(&cfg.mode));
            println!("  • Color Palette:  {} {}", title_case(&cfg.theme), sync);
            println!("  • Auto-Rotation:  {rot}");
            println!(
                "  • Target FPS:     {} FPS (AC) / {} FPS (Battery)",
                cfg.fps, cfg.battery_fps
            );
            println!("  • Config File:    {}", Config::config_file().display());
            0
        }
        "list-modes" | "modes" => {
            for m in valid_modes {
                println!("{m}");
            }
            0
        }
        "list-themes" | "themes" => {
            for t in THEMES {
                println!("{}", t.key);
            }
            0
        }
        "-h" | "--help" | "help" => {
            println!("{SELECT_DOC}");
            0
        }
        _ => {
            eprintln!("Unknown command: '{sub}'. Run 'omarchy-screensaver-select --help' for usage.");
            2
        }
    }
}

pub fn run_toggle(args: &[String]) -> i32 {
    let lock_path = paths::xdg_runtime_dir().join("omarchy-screensaver-toggle.lock");
    let cooldown_path = paths::xdg_runtime_dir().join("omarchy-screensaver-toggle.last");
    let state_dir = paths::xdg_state_home().join("omarchy/indicators");
    let stay_awake = state_dir.join("stay-awake");
    let marker = state_dir.join("stay-awake-screensaver");
    let pid_file = Config::pid_file();

    let lock_deadline = Instant::now() + Duration::from_secs(1);
    let _lock = loop {
        match FileLock::try_acquire(&lock_path) {
            Ok(Some(l)) => break l,
            Ok(None) if Instant::now() < lock_deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => return 0,
        }
    };

    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i128)
        .unwrap_or(0);
    if let Ok(last_s) = fs::read_to_string(&cooldown_path) {
        if let Ok(last_ms) = last_s.trim().parse::<i128>() {
            let diff = now_ms - last_ms;
            if (0..250).contains(&diff) {
                return 0;
            }
        }
    }
    let _ = fs::write(&cooldown_path, now_ms.to_string());

    let running_pid = check_running_screensaver_pid(&pid_file);
    if let Some(pid) = running_pid {
        unsafe {
            libc::kill(pid as libc::pid_t, libc::SIGTERM);
        }
        for _ in 0..10 {
            if !pid_is_alive(pid as i32) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = fs::remove_file(&pid_file);
        cleanup_stay_awake();
        if let Some(bin) = which_bin("omarchy-notification-send") {
            let _ = Command::new(bin)
                .args(["-g", "󱄄", "-t", "2000", "Study Display", "Ambient screensaver dismissed"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        return 0;
    }

    let _ = fs::create_dir_all(&state_dir);
    if !stay_awake.exists() {
        let _ = fs::write(&stay_awake, b"");
        let _ = fs::write(&marker, b"");
    }

    let err_log = Config::logs_dir().join("screensaver_stderr.log");
    if let Some(parent) = err_log.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let self_bin = which_bin("omarchy-screensaver")
        .or_else(|| std::env::current_exe().ok())
        .unwrap_or_else(|| PathBuf::from("omarchy-screensaver"));

    let log_out = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&err_log)
        .ok();

    let mut cmd = if let Some(inhibit) = which_bin("systemd-inhibit") {
        let mut c = Command::new(inhibit);
        c.args([
            "--what=idle",
            "--who=Omarchy Screensaver",
            "--why=Ambient Study Display",
        ])
        .arg(&self_bin)
        .arg("--ambient")
        .args(args);
        c
    } else {
        let mut c = Command::new(&self_bin);
        c.arg("--ambient").args(args);
        c
    };

    if let Some(f) = log_out {
        if let Ok(f2) = f.try_clone() {
            cmd.stdout(Stdio::from(f)).stderr(Stdio::from(f2));
        }
    }
    cmd.stdin(Stdio::null());
    let _ = cmd.spawn();

    if let Some(bin) = which_bin("omarchy-notification-send") {
        let _ = Command::new(bin)
            .args([
                "-g",
                "󱄄",
                "-t",
                "2500",
                "Study Display",
                "Ambient screensaver active (idle sleep & lock inhibited)",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    0
}

fn check_running_screensaver_pid(pid_file: &std::path::Path) -> Option<u32> {
    if let Ok(raw) = fs::read_to_string(pid_file) {
        if let Ok(pid) = raw.trim().parse::<u32>() {
            if pid_is_alive(pid as i32) {
                let cmdline = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
                let s = String::from_utf8_lossy(&cmdline);
                if s.contains("screensaver") {
                    return Some(pid);
                }
            }
        }
    }
    None
}

pub fn run_preview(args: &[String]) -> i32 {
    let valid_modes = available_modes();
    let mut mode: Option<String> = None;
    let mut duration: Option<String> = None;

    for arg in args {
        if arg.chars().all(|c| c.is_ascii_digit()) && !arg.is_empty() {
            duration = Some(arg.clone());
        } else if valid_modes.contains(&arg.as_str()) {
            mode = Some(arg.clone());
        }
    }

    let self_bin = which_bin("omarchy-screensaver")
        .or_else(|| std::env::current_exe().ok())
        .unwrap_or_else(|| PathBuf::from("omarchy-screensaver"));

    let mut cmd_args = vec!["--preview".to_string()];
    if let Some(m) = mode {
        cmd_args.push("--mode".to_string());
        cmd_args.push(m);
    }
    if let Some(d) = duration {
        cmd_args.push("--duration".to_string());
        cmd_args.push(d);
    }

    let err = Command::new(self_bin).args(&cmd_args).exec();
    eprintln!("Failed to exec omarchy-screensaver: {err}");
    1
}

pub fn run_smart_refresh(args: &[String]) -> i32 {
    let mut device = "nvme0n1".to_string();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--device" && i + 1 < args.len() {
            device = args[i + 1].clone();
            i += 2;
        } else if let Some(val) = args[i].strip_prefix("--device=") {
            device = val.to_string();
            i += 1;
        } else if args[i] == "-h" || args[i] == "--help" {
            println!("Usage: omarchy-screensaver-smart-refresh [--device nvme0n1]");
            return 0;
        } else {
            i += 1;
        }
    }

    if !is_valid_nvme_ns(&device) {
        eprintln!("Use an NVMe namespace such as nvme0n1");
        return 2;
    }

    let mut tool = which_bin("smartctl");
    if tool.is_none() {
        println!("Installing the official smartmontools diagnostic package. A desktop authentication prompt may appear.");
        let st = Command::new("pkexec")
            .args(["/usr/bin/pacman", "-S", "--needed", "--noconfirm", "--", "smartmontools"])
            .status();
        match st {
            Ok(s) if s.success() => tool = Some(PathBuf::from("/usr/bin/smartctl")),
            Ok(s) => return s.code().unwrap_or(1),
            Err(_) => return 1,
        }
    }
    let tool = tool.unwrap();
    let dev_arg = format!("/dev/{device}");
    let mut info = query_smartctl(&tool, &dev_arg, false);
    if info.get("host_reads").is_none() || info.get("host_writes").is_none() {
        println!("Reading NVMe SMART counters only. Authorize the system diagnostic in the desktop prompt.");
        info = query_smartctl(&tool, &dev_arg, true);
    }
    let (Some(reads), Some(writes)) = (
        info.get("host_reads").and_then(|v| v.as_u64()),
        info.get("host_writes").and_then(|v| v.as_u64()),
    ) else {
        println!("SMART command counts are unavailable; no snapshot was changed.");
        return 1;
    };

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let data = serde_json::json!({
        "device": device,
        "updated_at": now,
        "read_commands": reads,
        "write_commands": writes,
    });
    let cache_path = Config::config_dir().join("smart-cache.json");
    if atomic_write_str(&cache_path, &data.to_string()).is_err() {
        return 1;
    }
    println!("Saved read/write command totals. No disk contents or identifying SMART fields were saved.");
    0
}

fn is_valid_nvme_ns(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("nvme") else {
        return false;
    };
    let Some((a, b)) = rest.split_once('n') else {
        return false;
    };
    !a.is_empty() && a.chars().all(|c| c.is_ascii_digit()) && !b.is_empty() && b.chars().all(|c| c.is_ascii_digit())
}

fn query_smartctl(tool: &std::path::Path, dev_arg: &str, use_pkexec: bool) -> serde_json::Map<String, serde_json::Value> {
    let out = if use_pkexec {
        Command::new("pkexec")
            .arg(tool)
            .args(["-a", "-j", dev_arg])
            .output()
    } else {
        Command::new(tool).args(["-a", "-j", dev_arg]).output()
    };
    let Ok(out) = out else {
        return serde_json::Map::new();
    };
    serde_json::from_slice::<serde_json::Value>(&out.stdout)
        .ok()
        .and_then(|v| {
            v.get("nvme_smart_health_information_log")
                .and_then(|x| x.as_object())
                .cloned()
        })
        .unwrap_or_default()
}

pub fn run_menu(args: &[String]) -> i32 {
    if args.iter().any(|a| a == "-h" || a == "--help" || a == "help") {
        println!(
            "Usage: omarchy-screensaver-menu [OPTIONS]\n\n\
             Interactive manager and selector for Omarchy Screensaver Engine.\n\n\
             Options:\n  --tui   Launch interactive terminal TUI (powered by Gum)\n  --hud   Open the Quickshell floating modal HUD selector\n  --gui   Launch terminal TUI in presentation window\n  -h, --help Show this help message"
        );
        return 0;
    }

    let first = args.first().map(String::as_str).unwrap_or("");
    let stdin_is_tty = unsafe { libc::isatty(0) == 1 };
    if first == "--hud" || (!stdin_is_tty && first != "--tui" && first != "--gui") {
        let mut cmd = Command::new("omarchy-menu-screensaver");
        cmd.args(args);
        let _ = cmd.exec();
        return 1;
    }

    if first == "--gui" {
        let self_exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("omarchy-screensaver-menu"));
        let err = Command::new("omarchy-launch-floating-terminal-with-presentation")
            .arg(self_exe)
            .arg("--tui")
            .exec();
        eprintln!("Failed to launch presentation terminal: {err}");
        return 1;
    }

    if which_bin("gum").is_none() {
        eprintln!("Notice: 'gum' is not installed, falling back to GUI HUD modal...");
        let _ = Command::new("omarchy-menu-screensaver").exec();
        return 1;
    }

    loop {
        print!("\x1B[2J\x1B[1;1H");
        let _ = std::io::stdout().flush();
        let cfg = Config::load(None);
        let rot = if cfg.rotation { "Enabled" } else { "Disabled" };

        let _ = Command::new("gum")
            .args([
                "style",
                "--border",
                "rounded",
                "--margin",
                "1 0",
                "--padding",
                "1 2",
                "--border-foreground",
                "212",
                "--bold",
                "󱄄  Omarchy Screensaver Engine",
                "",
                &format!("Active Mode:    {}", cfg.mode),
                &format!("Color Palette:  {}", cfg.theme),
                &format!("Auto-Rotation:  {rot}"),
            ])
            .status();

        let mut gum_args = vec![
            "choose".to_string(),
            "--cursor=󰅂 ".to_string(),
            "--header=Select an action or visual mode:".to_string(),
        ];
        for m in MODES {
            gum_args.push(format!("{}  Mode: {}", m.icon, m.label));
        }
        gum_args.push("󰑖  Toggle Auto-Rotation".to_string());
        gum_args.push("󰏘  Select Color Palette...".to_string());
        gum_args.push("󱄄  Preview Current Mode (5s)".to_string());
        gum_args.push("󰐥  Launch Screensaver Fullscreen Now".to_string());
        gum_args.push("⚙  Edit Configuration File".to_string());
        gum_args.push("󰅖  Exit".to_string());

        let out = Command::new("gum").args(&gum_args).output();
        let Ok(out) = out else {
            break;
        };
        if !out.status.success() {
            break;
        }
        let choice = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if choice.contains("Exit") {
            break;
        } else if choice.contains("Toggle Auto-Rotation") {
            run_select(&["rotation".into(), "toggle".into()]);
        } else if choice.contains("Select Color Palette") {
            crate::browser::run_browser(&["--themes".into()]);
        } else if choice.contains("Preview Current Mode") {
            run_preview(&[cfg.mode, "5".into()]);
        } else if choice.contains("Launch Screensaver") {
            let _ = Command::new("omarchy-launch-screensaver").arg("force").status();
            break;
        } else if choice.contains("Edit Configuration File") {
            let _ = Command::new("omarchy-launch-config-editor")
                .arg(Config::config_file())
                .status();
        } else if let Some(m) = MODES.iter().find(|m| choice.contains(m.label)) {
            run_select(&["mode".into(), m.key.to_string()]);
        }
    }
    0
}
