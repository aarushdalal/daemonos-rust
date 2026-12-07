#![allow(dead_code)]
mod app;
mod audio;
mod browser;
mod catalog;
mod cli;
mod config;
mod metrics;
mod modes;
mod mpris;
mod satisfying;
mod theme;
mod wallpaper;
mod window;

use crate::app::{cleanup_stay_awake, pid_file_path, run_screensaver_app};
use crate::catalog::available_modes;
use crate::config::Config;
use crate::theme::ThemeManager;
use clap::Parser;
use omarchy_core::io::pid_is_alive;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

#[derive(Parser, Debug)]
#[command(
    name = "omarchy-screensaver",
    about = "A polished, lightweight, highly customizable screensaver for Omarchy Linux."
)]
struct ScreensaverArgs {
    /// Launch screensaver in preview mode (press any key or ESC to exit).
    #[arg(short = 'p', long = "preview")]
    preview: bool,

    /// Force a specific visual mode.
    #[arg(short = 'm', long = "mode")]
    mode: Option<String>,

    /// Display real-time diagnostics HUD (FPS, CPU, RAM, theme, monitor).
    #[arg(short = 'd', long = "debug")]
    debug: bool,

    /// Show screensaver running status and active settings.
    #[arg(short = 's', long = "status")]
    status: bool,

    /// Stop any currently running screensaver instances.
    #[arg(short = 'k', long = "stop")]
    stop: bool,

    /// Display current configuration file path and contents.
    #[arg(short = 'c', long = "config")]
    show_config: bool,

    /// Launch screensaver in ambient desk/study mode (inhibits idle sleep and lock; optimized dismissal).
    #[arg(short = 'a', long = "ambient")]
    ambient: bool,

    /// Application WM_CLASS / app_id.
    #[arg(long = "class", default_value = "org.omarchy.screensaver", hide = true)]
    app_class: String,

    /// Optional auto-dismiss duration in seconds (typically for previews).
    #[arg(long = "duration", hide = true)]
    duration: Option<u64>,

    /// List all supported visual modes.
    #[arg(long = "list-modes")]
    list_modes: bool,
}

fn get_running_pid() -> Option<u32> {
    let pid_file = pid_file_path();
    let raw = fs::read_to_string(&pid_file).ok()?;
    match raw.trim().parse::<u32>() {
        Ok(pid) if pid_is_alive(pid as i32) => Some(pid),
        _ => {
            let _ = fs::remove_file(&pid_file);
            None
        }
    }
}

fn cmd_stop() {
    if let Some(pid) = get_running_pid() {
        println!("Stopping Omarchy Screensaver (PID {pid})...");
        let rc = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        if rc == 0 {
            println!("Screensaver stopped successfully.");
        } else {
            eprintln!("Error stopping screensaver: {}", std::io::Error::last_os_error());
        }
    } else {
        println!("Omarchy Screensaver is not currently running.");
    }
    cleanup_stay_awake();
}

fn cmd_status() {
    let pid = get_running_pid();
    let cfg = Config::load(None);
    let tm = ThemeManager::new(&cfg.theme, Config::themes_dir());
    println!("Omarchy Screensaver Status");
    println!("──────────────────────────────────────────");
    if let Some(p) = pid {
        println!("State         : RUNNING (PID {p})");
    } else {
        println!("State         : IDLE (Not running)");
    }
    println!("Configured Mode: {}", cfg.mode);
    println!(
        "Rotation      : {} ({}s)",
        if cfg.rotation { "Enabled" } else { "Disabled" },
        cfg.rotation_interval
    );
    println!("Active Theme  : {} ({})", tm.palette.name, cfg.theme);
    println!("Config File   : {}", Config::config_file().display());
    println!(
        "Framerate     : {} FPS (AC) / {} FPS (Battery)",
        cfg.fps, cfg.battery_fps
    );
    println!("Multi-Monitor : {}", cfg.multi_monitor);
}

fn cmd_show_config() {
    let _cfg = Config::load(None);
    let path = Config::config_file();
    println!("# Location: {}\n", path.display());
    if let Ok(text) = fs::read_to_string(&path) {
        println!("{text}");
    } else {
        println!("Default configuration (not yet written to disk).");
    }
}

fn run_screensaver_cli() -> i32 {
    let args = ScreensaverArgs::parse();

    if args.list_modes {
        for m in available_modes() {
            println!("{m}");
        }
        return 0;
    }

    if let Some(ref mode) = args.mode {
        if !available_modes().contains(&mode.as_str()) {
            eprintln!(
                "error: invalid value '{mode}' for '--mode <MODE>'\nAvailable modes: {}",
                available_modes().join(", ")
            );
            return 2;
        }
    }

    if args.stop {
        cmd_stop();
        return 0;
    }
    if args.status {
        cmd_status();
        return 0;
    }
    if args.show_config {
        cmd_show_config();
        return 0;
    }

    if !args.preview {
        if let Some(running) = get_running_pid() {
            println!("[omarchy-screensaver] Already running with PID {running}. Exiting.");
            return 0;
        }
    }

    let config = Config::load(None);
    let rc = run_screensaver_app(
        config,
        args.mode,
        args.preview,
        args.debug,
        args.ambient,
        &args.app_class,
        args.duration,
    );

    if args.ambient && !args.preview {
        cleanup_stay_awake();
    }
    rc
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = std::env::args().collect();
    let argv0 = raw_args
        .first()
        .and_then(|s| Path::new(s).file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("omarchy-screensaver");

    let mut rest = if raw_args.len() > 1 {
        raw_args[1..].to_vec()
    } else {
        Vec::new()
    };

    // Allow explicit `--multicall <name>` invocation for wrapper scripts or tests.
    let dispatch_name: String = if rest.first().map(String::as_str) == Some("--multicall") && rest.len() >= 2 {
        let name = rest[1].clone();
        rest.drain(..2);
        name
    } else {
        argv0.to_string()
    };

    let code = match dispatch_name.as_str() {
        "omarchy-screensaver-select" => cli::run_select(&rest),
        "omarchy-screensaver-toggle" => cli::run_toggle(&rest),
        "omarchy-screensaver-menu" => cli::run_menu(&rest),
        "omarchy-menu-screensaver" => browser::run_browser(&rest),
        "omarchy-screensaver-preview" => cli::run_preview(&rest),
        "omarchy-screensaver-smart-refresh" => cli::run_smart_refresh(&rest),
        "omarchy-satisfying-settings" => satisfying::preferences::run_preferences_cli(&rest),
        _ => run_screensaver_cli(),
    };

    ExitCode::from((code & 0xff) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{available_modes, is_gpu_mode};
    use crate::modes::create_mode;
    use crate::satisfying::preferences::Preferences;
    use crate::satisfying::routing::plan_routes;
    use crate::satisfying::settings::{validate, ALL_SATISFYING_EFFECTS};
    use crate::theme::ThemePalette;

    #[test]
    fn all_42_modes_catalogued_and_valid() {
        let modes = available_modes();
        assert_eq!(modes.len(), 42);
        let gpu_count = modes.iter().filter(|m| is_gpu_mode(m)).count();
        assert_eq!(gpu_count, 24);
        assert_eq!(ALL_SATISFYING_EFFECTS.len(), 24);
    }

    #[test]
    fn cairo_18_modes_render_cleanly_offscreen() {
        let cfg = Config::default();
        let theme = ThemePalette::default();
        let surf = cairo::ImageSurface::create(cairo::Format::ARgb32, 320, 180).unwrap();
        let cr = cairo::Context::new(&surf).unwrap();
        let metrics = crate::metrics::SystemMetrics::new(10);

        for name in available_modes() {
            if is_gpu_mode(name) {
                continue;
            }
            let mut mode = create_mode(name, theme.clone(), cfg.clone(), 0);
            mode.on_resize(320, 180);
            mode.update(0.016, Some(&metrics), None);
            mode.render(&cr, 320, 180, 1.0);
            mode.close();
        }
    }

    #[test]
    fn satisfying_settings_routing_and_preferences_work() {
        for &effect in ALL_SATISFYING_EFFECTS {
            let validated = validate(effect, None).expect("validate default params");
            assert!(validated.contains_key("speed"));
        }

        let plan = plan_routes(42, 6, 0.15, 24);
        assert!(!plan.nodes.is_empty());
        assert!(!plan.paths.is_empty());

        let pref = Preferences::load(None).expect("load or default preferences");
        assert!(!pref.quality().is_empty());
    }
}
