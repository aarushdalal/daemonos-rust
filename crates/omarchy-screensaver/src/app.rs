use crate::catalog::available_modes;
use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::mpris::MprisClient;
use crate::theme::ThemeManager;
use crate::window::{AppSharedState, ScreensaverWindow};
use gdk4::prelude::*;
use gtk4::prelude::*;
use gtk4::Application;
use omarchy_core::hypr::HyprClient;
use omarchy_core::io::atomic_write_str;
use omarchy_core::paths;
use std::cell::RefCell;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn pid_file_path() -> std::path::PathBuf {
    Config::pid_file()
}

pub fn log_file_path() -> std::path::PathBuf {
    Config::logs_dir().join("screensaver.log")
}

pub fn stay_awake_marker_path() -> std::path::PathBuf {
    paths::xdg_state_home().join("omarchy/indicators/stay-awake-screensaver")
}

pub fn stay_awake_file_path() -> std::path::PathBuf {
    paths::xdg_state_home().join("omarchy/indicators/stay-awake")
}

pub fn cleanup_stay_awake() {
    let marker = stay_awake_marker_path();
    let stay_awake = stay_awake_file_path();
    if marker.exists() {
        let _ = fs::remove_file(&marker);
        if stay_awake.exists() {
            let _ = fs::remove_file(&stay_awake);
        }
    }
}

pub fn append_log(message: &str) {
    let log_path = log_file_path();
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_path) {
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let _ = writeln!(f, "[{now}] {message}");
    }
}

fn config_signature() -> Option<(i64, u64)> {
    let md = fs::metadata(Config::config_file()).ok()?;
    Some((md.mtime_nsec(), md.len()))
}

struct ControllerState {
    config: Config,
    forced_mode: Option<String>,
    is_preview: bool,
    is_debug: bool,
    is_ambient: bool,
    selected_mode: String,
    current_mode: String,
    saved_mode_before_audio: Option<String>,
    saved_mode_before_visualizer_toggle: Option<String>,
    windows: Vec<Rc<ScreensaverWindow>>,
    theme_manager: ThemeManager,
    mpris: Option<MprisClient>,
    rotation_idx: usize,
    rotation_timer_id: Option<glib::SourceId>,
    config_signature: Option<(i64, u64)>,
    rotation_modes: Vec<String>,
    is_dismissed: bool,
    app: Application,
    shared: Rc<RefCell<AppSharedState>>,
}

pub fn run_screensaver_app(
    config: Config,
    forced_mode: Option<String>,
    is_preview: bool,
    is_debug: bool,
    is_ambient: bool,
    app_class: &str,
    duration_secs: Option<u64>,
) -> i32 {
    glib::set_prgname(Some(app_class));
    glib::set_application_name("Omarchy Screensaver");

    let app = Application::builder()
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();

    let all_modes: Vec<String> = available_modes().into_iter().map(str::to_string).collect();
    let mut selected_mode = forced_mode.clone().unwrap_or_else(|| config.mode.clone());
    if !all_modes.iter().any(|m| m == &selected_mode) && selected_mode != "auto" {
        selected_mode = "clock".to_string();
    }
    let current_mode = selected_mode.clone();

    let mut rotation_modes: Vec<String> = config
        .rotation_modes
        .iter()
        .filter(|m| all_modes.iter().any(|a| a == *m))
        .cloned()
        .collect();
    if rotation_modes.is_empty() {
        rotation_modes = all_modes.clone();
    }

    let theme_manager = ThemeManager::new(&config.theme, Config::themes_dir());
    let shared = Rc::new(RefCell::new(AppSharedState {
        metrics: SystemMetrics::new(120),
        media_info: None,
        dismiss_cb: None,
        toggle_visualizer_cb: None,
    }));

    let ctrl = Rc::new(RefCell::new(ControllerState {
        config,
        forced_mode,
        is_preview,
        is_debug,
        is_ambient,
        selected_mode,
        current_mode,
        saved_mode_before_audio: None,
        saved_mode_before_visualizer_toggle: None,
        windows: Vec::new(),
        theme_manager,
        mpris: None,
        rotation_idx: 0,
        rotation_timer_id: None,
        config_signature: config_signature(),
        rotation_modes,
        is_dismissed: false,
        app: app.clone(),
        shared: Rc::clone(&shared),
    }));

    // Wire dismiss and toggle_visualizer callbacks into AppSharedState
    let ctrl_dismiss = Rc::clone(&ctrl);
    let dismiss_fn: Rc<dyn Fn()> = Rc::new(move || {
        dismiss_controller(&ctrl_dismiss);
    });
    let ctrl_toggle = Rc::clone(&ctrl);
    let toggle_fn: Rc<dyn Fn()> = Rc::new(move || {
        toggle_visualizer(&ctrl_toggle);
    });
    {
        let mut sh = shared.borrow_mut();
        sh.dismiss_cb = Some(dismiss_fn);
        sh.toggle_visualizer_cb = Some(toggle_fn);
    }

    let ctrl_act = Rc::clone(&ctrl);
    app.connect_activate(move |gtk_app| {
        on_activate(gtk_app, &ctrl_act, duration_secs);
    });

    app.run_with_args::<&str>(&[]).into()
}

fn on_activate(gtk_app: &Application, ctrl_rc: &Rc<RefCell<ControllerState>>, duration_secs: Option<u64>) {
    {
        let c = ctrl_rc.borrow();
        if !c.is_preview {
            let pid_path = pid_file_path();
            if let Some(parent) = pid_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = atomic_write_str(&pid_path, &std::process::id().to_string());
        }
    }

    setup_signals(ctrl_rc);

    let Some(display) = gdk4::Display::default() else {
        eprintln!("[omarchy-screensaver] Error: No default Wayland/GDK display found.");
        gtk_app.quit();
        return;
    };

    let monitors = display.monitors();
    let n_monitors = monitors.n_items();
    if n_monitors == 0 {
        eprintln!("[omarchy-screensaver] Error: No monitors detected.");
        gtk_app.quit();
        return;
    }

    let (active_mode_name, multi_monitor, config_clone, theme_palette, is_preview, is_debug, is_ambient, shared_rc) = {
        let c = ctrl_rc.borrow();
        let active = if c.current_mode == "auto" {
            c.rotation_modes
                .first()
                .cloned()
                .unwrap_or_else(|| "clock".to_string())
        } else {
            c.current_mode.clone()
        };
        append_log(&format!(
            "Startup: mode={} theme={} monitors={} preview={} debug={} ambient={}",
            c.current_mode, c.theme_manager.palette.name, n_monitors, c.is_preview, c.is_debug, c.is_ambient
        ));
        (
            active,
            c.config.multi_monitor.clone(),
            c.config.clone(),
            c.theme_manager.palette.clone(),
            c.is_preview,
            c.is_debug,
            c.is_ambient,
            Rc::clone(&c.shared),
        )
    };

    let count = if multi_monitor == "single" || n_monitors <= 1 {
        1
    } else {
        n_monitors
    };

    let mut created_windows = Vec::with_capacity(count as usize);
    for i in 0..count {
        let Some(obj) = monitors.item(i) else {
            continue;
        };
        let Ok(mon) = obj.downcast::<gdk4::Monitor>() else {
            continue;
        };
        let win = ScreensaverWindow::new(
            gtk_app,
            mon,
            i as usize,
            config_clone.clone(),
            theme_palette.clone(),
            active_mode_name.clone(),
            is_preview,
            is_debug,
            is_ambient,
            Rc::clone(&shared_rc),
        );
        win.window.present();
        created_windows.push(win);
    }

    ctrl_rc.borrow_mut().windows = created_windows;

    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        schedule_hyprland_reanchor(ctrl_rc);
    }

    if let Some(secs) = duration_secs.filter(|s| *s > 0) {
        let ctrl_dur = Rc::clone(ctrl_rc);
        glib::timeout_add_seconds_local_once(secs as u32, move || {
            dismiss_controller(&ctrl_dur);
        });
    }

    let ctrl_def = Rc::clone(ctrl_rc);
    glib::idle_add_local_once(move || {
        deferred_setup(&ctrl_def);
    });
}

fn schedule_hyprland_reanchor(ctrl_rc: &Rc<RefCell<ControllerState>>) {
    fn attempt_reanchor(ctrl_rc: Rc<RefCell<ControllerState>>, attempt: u8) {
        if ctrl_rc.borrow().is_dismissed {
            return;
        }
        let Some(hypr) = HyprClient::from_env() else {
            return;
        };
        let Ok(monitors_val) = hypr.monitors_json() else {
            return;
        };
        let Ok(clients_val) = hypr.clients_json() else {
            return;
        };

        let mut monitor_workspaces = std::collections::HashMap::new();
        if let Some(arr) = monitors_val.as_array() {
            for m in arr {
                let m_id = m.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                if let Some(ws_id) = m
                    .get("activeWorkspace")
                    .and_then(|w| w.get("id"))
                    .and_then(|v| v.as_i64())
                {
                    monitor_workspaces.insert(m_id, ws_id.to_string());
                }
            }
        }

        let my_pid = std::process::id() as i64;
        let mut found = false;
        if let Some(arr) = clients_val.as_array() {
            for client in arr {
                if client.get("pid").and_then(|v| v.as_i64()) != Some(my_pid) {
                    continue;
                }
                found = true;
                let ws_name = client
                    .get("workspace")
                    .and_then(|w| w.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let m_id = client.get("monitor").and_then(|v| v.as_i64()).unwrap_or(0);
                let target_ws = monitor_workspaces
                    .get(&m_id)
                    .map(String::as_str)
                    .unwrap_or("1");
                let addr = client.get("address").and_then(|v| v.as_str()).unwrap_or("");
                let target = if addr.is_empty() {
                    "class:org.omarchy.screensaver".to_string()
                } else {
                    format!("address:{addr}")
                };

                if ws_name.contains("special") || ws_name != target_ws {
                    let _ = hypr.dispatch(&format!(
                        "hl.dsp.window.move({{ workspace = '{target_ws}', window = '{target}' }})"
                    ));
                    append_log(&format!(
                        "Hyprland reanchor: moved window {target} from {ws_name} to workspace {target_ws}"
                    ));
                }

                for win in &ctrl_rc.borrow().windows {
                    let inner = win.inner.borrow();
                    win.window.fullscreen_on_monitor(&inner.monitor);
                }

                let fs_client = client.get("fullscreenClient").and_then(|v| v.as_i64());
                let fs = client.get("fullscreen").and_then(|v| v.as_i64());
                if fs_client != Some(2) || fs != Some(2) {
                    if !addr.is_empty() {
                        let _ = hypr.dispatch(&format!("hl.dsp.focus({{ window = 'address:{addr}' }})"));
                    }
                    let _ = hypr.dispatch("hl.dsp.window.fullscreen({ mode = 'fullscreen', action = 'set' })");
                }
            }
        }

        if !found && attempt < 8 {
            glib::timeout_add_local_once(Duration::from_millis(35), move || {
                attempt_reanchor(ctrl_rc, attempt + 1);
            });
        }
    }

    let ctrl_clone = Rc::clone(ctrl_rc);
    glib::timeout_add_local_once(Duration::from_millis(30), move || {
        attempt_reanchor(ctrl_clone, 0);
    });
}

fn deferred_setup(ctrl_rc: &Rc<RefCell<ControllerState>>) {
    if ctrl_rc.borrow().is_dismissed {
        return;
    }

    // Initialize MPRIS + Audio spectrum client
    {
        let bar_count = ctrl_rc.borrow().config.visualizer_bar_count;
        let mut mpris = MprisClient::new(bar_count);
        let initial_media = mpris.poll(true);
        let should_auto_vis = {
            let mut c = ctrl_rc.borrow_mut();
            c.shared.borrow_mut().media_info = initial_media.clone();
            c.mpris = Some(mpris);
            initial_media.as_ref().is_some_and(|m| m.is_playing)
                && c.config.visualizer_auto_switch_on_play
                && c.forced_mode.is_none()
                && !c.is_preview
                && !c.is_ambient
                && c.current_mode != "visualizer"
        };
        if should_auto_vis {
            let prev_mode = ctrl_rc.borrow().current_mode.clone();
            ctrl_rc.borrow_mut().saved_mode_before_audio = Some(prev_mode.clone());
            switch_mode(ctrl_rc, "visualizer");
            append_log(&format!(
                "Media playing at launch: auto-switched to visualizer (saved: {prev_mode})"
            ));
        }
    }

    // Metrics timer (500ms)
    let ctrl_metrics = Rc::clone(ctrl_rc);
    glib::timeout_add_local(Duration::from_millis(500), move || {
        let c = ctrl_metrics.borrow();
        if c.is_dismissed {
            return glib::ControlFlow::Break;
        }
        let ac_online = {
            let mut sh = c.shared.borrow_mut();
            sh.metrics.update(false);
            sh.metrics.ac_online
        };
        for w in &c.windows {
            w.sync_power(ac_online);
        }
        glib::ControlFlow::Continue
    });

    // Config & theme reload timer (1500ms)
    let ctrl_theme = Rc::clone(ctrl_rc);
    glib::timeout_add_local(Duration::from_millis(1500), move || {
        if ctrl_theme.borrow().is_dismissed {
            return glib::ControlFlow::Break;
        }
        reload_config_if_changed(&ctrl_theme);
        let updated_palette = {
            let mut c = ctrl_theme.borrow_mut();
            if c.theme_manager.check_for_updates() {
                Some(c.theme_manager.palette.clone())
            } else {
                None
            }
        };
        if let Some(palette) = updated_palette {
            append_log(&format!("Theme reloaded: {}", palette.name));
            for w in &ctrl_theme.borrow().windows {
                w.set_theme(&palette);
            }
        }
        glib::ControlFlow::Continue
    });

    // MPRIS timer (250ms)
    let ctrl_mpris = Rc::clone(ctrl_rc);
    glib::timeout_add_local(Duration::from_millis(250), move || {
        if ctrl_mpris.borrow().is_dismissed {
            return glib::ControlFlow::Break;
        }
        on_mpris_timer(&ctrl_mpris);
        glib::ControlFlow::Continue
    });

    configure_rotation_timer(ctrl_rc);
}

fn configure_rotation_timer(ctrl_rc: &Rc<RefCell<ControllerState>>) {
    let interval_secs = {
        let mut c = ctrl_rc.borrow_mut();
        if let Some(id) = c.rotation_timer_id.take() {
            id.remove();
        }
        if c.config.rotation && c.forced_mode.is_none() && !c.is_preview {
            Some(c.config.rotation_interval.max(10))
        } else {
            None
        }
    };

    if let Some(secs) = interval_secs {
        let ctrl_rot = Rc::clone(ctrl_rc);
        let id = glib::timeout_add_seconds_local(secs as u32, move || {
            let next_mode = {
                let mut c = ctrl_rot.borrow_mut();
                if c.is_dismissed {
                    return glib::ControlFlow::Break;
                }
                if c.rotation_modes.is_empty() {
                    return glib::ControlFlow::Continue;
                }
                c.rotation_idx = (c.rotation_idx + 1) % c.rotation_modes.len();
                c.rotation_modes[c.rotation_idx].clone()
            };
            switch_mode(&ctrl_rot, &next_mode);
            glib::ControlFlow::Continue
        });
        ctrl_rc.borrow_mut().rotation_timer_id = Some(id);
    }
}

fn reload_config_if_changed(ctrl_rc: &Rc<RefCell<ControllerState>>) {
    let sig = config_signature();
    {
        let c = ctrl_rc.borrow();
        if sig.is_none() || sig == c.config_signature {
            return;
        }
    }

    let Ok(new_cfg) = Config::try_load(&Config::config_file()) else {
        return;
    };
    let all_modes = available_modes();
    if !all_modes.contains(&new_cfg.mode.as_str()) && new_cfg.mode != "auto" {
        return;
    }

    let (mode_to_switch, rotation_changed) = {
        let mut c = ctrl_rc.borrow_mut();
        c.config_signature = sig;
        let old = c.config.clone();
        c.config = new_cfg.clone();

        for w in &c.windows {
            w.set_config(&new_cfg);
        }

        if new_cfg.theme != old.theme {
            c.theme_manager = ThemeManager::new(&new_cfg.theme, Config::themes_dir());
            let palette = c.theme_manager.palette.clone();
            for w in &c.windows {
                w.set_theme(&palette);
            }
            append_log(&format!("Palette selection applied: {}", new_cfg.theme));
        }

        let mut rot: Vec<String> = new_cfg
            .rotation_modes
            .iter()
            .filter(|m| all_modes.contains(&m.as_str()))
            .cloned()
            .collect();
        if rot.is_empty() {
            rot = all_modes.into_iter().map(str::to_string).collect();
        }
        c.rotation_modes = rot;

        let selection_requested = new_cfg.mode != c.selected_mode
            || (new_cfg.raw_toml == old.raw_toml && c.current_mode != new_cfg.mode);

        let switch_to = if c.forced_mode.is_none() && !c.is_preview && selection_requested {
            c.selected_mode = new_cfg.mode.clone();
            c.saved_mode_before_audio = None;
            c.saved_mode_before_visualizer_toggle = None;
            let target = if new_cfg.mode == "auto" {
                c.rotation_modes
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "clock".to_string())
            } else {
                new_cfg.mode.clone()
            };
            append_log(&format!("Selection applied live: {}", new_cfg.mode));
            Some(target)
        } else {
            None
        };

        let rot_changed = (old.rotation, old.rotation_interval, old.rotation_modes)
            != (new_cfg.rotation, new_cfg.rotation_interval, new_cfg.rotation_modes);

        append_log(&format!(
            "Settings applied live: mode={} theme={} rotation={}",
            new_cfg.mode, new_cfg.theme, new_cfg.rotation
        ));

        (switch_to, rot_changed)
    };

    if let Some(target) = mode_to_switch {
        switch_mode(ctrl_rc, &target);
    }

    {
        let mut c = ctrl_rc.borrow_mut();
        c.rotation_idx = c
            .rotation_modes
            .iter()
            .position(|m| m == &c.current_mode)
            .unwrap_or(0);
    }

    if rotation_changed {
        configure_rotation_timer(ctrl_rc);
    }
}

fn on_mpris_timer(ctrl_rc: &Rc<RefCell<ControllerState>>) {
    let action = {
        let mut c = ctrl_rc.borrow_mut();
        let was_playing = c
            .shared
            .borrow()
            .media_info
            .as_ref()
            .is_some_and(|m| m.is_playing);
        let new_media = c.mpris.as_mut().and_then(|m| m.poll(false));
        let is_playing = new_media.as_ref().is_some_and(|m| m.is_playing);
        c.shared.borrow_mut().media_info = new_media;

        if !was_playing
            && is_playing
            && c.config.visualizer_auto_switch_on_play
            && c.forced_mode.is_none()
            && !c.is_preview
            && !c.is_ambient
            && c.current_mode != "visualizer"
        {
            c.saved_mode_before_audio = Some(c.current_mode.clone());
            Some(("visualizer".to_string(), format!("Media started: auto-switched to visualizer (saved: {})", c.current_mode), false))
        } else if was_playing
            && !is_playing
            && c.forced_mode.is_none()
            && !c.is_preview
            && c.saved_mode_before_visualizer_toggle.is_none()
            && c.current_mode == "visualizer"
        {
            let mut target = c
                .saved_mode_before_audio
                .take()
                .unwrap_or_else(|| c.selected_mode.clone());
            if target == "auto" {
                target = c
                    .rotation_modes
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "clock".to_string());
            }
            if target != "visualizer" {
                Some((target.clone(), format!("Media paused/stopped: reverted to mode '{target}'"), true))
            } else {
                None
            }
        } else {
            None
        }
    };

    if let Some((mode, log_msg, clear_saved)) = action {
        switch_mode(ctrl_rc, &mode);
        append_log(&log_msg);
        if clear_saved {
            ctrl_rc.borrow_mut().saved_mode_before_audio = None;
        }
    }
}

fn switch_mode(ctrl_rc: &Rc<RefCell<ControllerState>>, mode_name: &str) {
    let windows = {
        let mut c = ctrl_rc.borrow_mut();
        if !available_modes().contains(&mode_name) || c.current_mode == mode_name {
            return;
        }
        c.current_mode = mode_name.to_string();
        append_log(&format!("Mode switched to: {mode_name}"));
        c.windows.clone()
    };

    for win in windows {
        win.set_mode(mode_name);
    }
}

fn toggle_visualizer(ctrl_rc: &Rc<RefCell<ControllerState>>) {
    let action = {
        let mut c = ctrl_rc.borrow_mut();
        if c.is_dismissed {
            return;
        }
        let bar_count = c.config.visualizer_bar_count;
        if c.mpris.is_none() {
            c.mpris = Some(MprisClient::new(bar_count));
        }
        let media = c.mpris.as_mut().and_then(|m| m.poll(true));
        let is_playing = media.as_ref().is_some_and(|m| m.is_playing);
        c.shared.borrow_mut().media_info = media;

        if c.current_mode == "visualizer" {
            let mut target = c
                .saved_mode_before_visualizer_toggle
                .take()
                .or_else(|| c.saved_mode_before_audio.clone())
                .or_else(|| {
                    if c.selected_mode != "visualizer" {
                        Some(c.selected_mode.clone())
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| "system".to_string());
            if target == "auto" {
                target = c
                    .rotation_modes
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "clock".to_string());
            }
            if target == "visualizer" {
                target = "system".to_string();
            }
            (
                target.clone(),
                format!("Visualizer toggled OFF -> restored mode '{target}'"),
            )
        } else {
            let prev = c.current_mode.clone();
            c.saved_mode_before_visualizer_toggle = Some(prev.clone());
            (
                "visualizer".to_string(),
                format!("Visualizer toggled ON (saved mode: '{prev}', media_playing={is_playing})"),
            )
        }
    };

    switch_mode(ctrl_rc, &action.0);
    append_log(&action.1);
}

fn dismiss_controller(ctrl_rc: &Rc<RefCell<ControllerState>>) {
    let (windows, app, is_preview, is_ambient) = {
        let mut c = ctrl_rc.borrow_mut();
        if c.is_dismissed {
            return;
        }
        c.is_dismissed = true;
        if let Some(id) = c.rotation_timer_id.take() {
            id.remove();
        }
        if let Some(ref mut m) = c.mpris {
            m.stop_audio();
        }
        (
            std::mem::take(&mut c.windows),
            c.app.clone(),
            c.is_preview,
            c.is_ambient,
        )
    };

    append_log("Dismissed by user interaction or signal");
    for win in windows {
        win.close();
    }
    if is_ambient && !is_preview {
        cleanup_stay_awake();
    }
    if !is_preview {
        let _ = fs::remove_file(pid_file_path());
    }
    app.quit();
}

fn setup_signals(ctrl_rc: &Rc<RefCell<ControllerState>>) {
    for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        let ctrl_sig = Rc::clone(ctrl_rc);
        glib::unix_signal_add_local(sig, move || {
            append_log(&format!("Received signal {sig}, terminating..."));
            dismiss_controller(&ctrl_sig);
            glib::ControlFlow::Break
        });
    }

    let ctrl_usr1 = Rc::clone(ctrl_rc);
    glib::unix_signal_add_local(libc::SIGUSR1, move || {
        append_log("Received SIGUSR1: triggering study mode visualizer toggle");
        toggle_visualizer(&ctrl_usr1);
        glib::ControlFlow::Continue
    });
}

#[allow(dead_code)]
fn _epoch_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}
