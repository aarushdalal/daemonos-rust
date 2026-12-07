use omarchy_core::hypr::HyprClient;
use omarchy_core::paths;
use std::collections::HashMap;
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedValue;

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_ABS: u16 = 0x03;

const SYN_REPORT: u16 = 0x00;

const BTN_TOOL_TRIPLETAP: u16 = 0x14e;
const BTN_TOOL_QUADTAP: u16 = 0x14f;

const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;

const SWIPE_DISTANCE_THRESHOLD: f64 = 200.0;
const SWIPE_DOMINANCE_RATIO: f64 = 1.05;
const MAX_TAP_DURATION_SEC: f64 = 0.32;
const MIN_TAP_DURATION_SEC: f64 = 0.02;
const MAX_TAP_MOVEMENT_SQ: f64 = 130.0 * 130.0;
const MEDIA_SWIPE_COOLDOWN_SEC: f64 = 0.65;
const WORKSPACE_SWIPE_COOLDOWN_SEC: f64 = 0.45;
const DOUBLE_TAP_TIMEOUT_SEC: f64 = 0.26;

#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    tv_sec: i64,
    tv_usec: i64,
    ev_type: u16,
    code: u16,
    value: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    PlayPause,
    Next,
    Previous,
    DoubleTap,
    SwipeUp,
    SwipeDown,
    WorkspaceNext,
    WorkspacePrev,
    Fullscreen,
}

pub trait ActionSink {
    fn handle_quad_tap(&mut self);
    fn send_action(&mut self, action: Action);
}

#[derive(Default)]
struct TapTimerState {
    pending_gen: Option<u64>,
    next_gen: u64,
}

struct FastActionDispatcher {
    bus: Option<Connection>,
    tap_state: Arc<(Mutex<TapTimerState>, Condvar)>,
}

impl FastActionDispatcher {
    fn new() -> Self {
        let bus = Connection::session().ok();
        let tap_state = Arc::new((Mutex::new(TapTimerState::default()), Condvar::new()));
        let bg_state = Arc::clone(&tap_state);
        std::thread::spawn(move || loop {
            let gen_to_fire = {
                let (lock, cvar) = &*bg_state;
                let mut guard = lock.lock().unwrap();
                while guard.pending_gen.is_none() {
                    guard = cvar.wait(guard).unwrap();
                }
                let expected = guard.pending_gen.unwrap();
                let (mut guard, _) = cvar
                    .wait_timeout(guard, Duration::from_secs_f64(DOUBLE_TAP_TIMEOUT_SEC))
                    .unwrap();
                if guard.pending_gen == Some(expected) {
                    guard.pending_gen = None;
                    Some(expected)
                } else {
                    None
                }
            };
            if gen_to_fire.is_some() {
                println!("[INFO] 4-Finger Tap -> Play/Pause");
                dispatch_action(Action::PlayPause, None);
            }
        });
        Self { bus, tap_state }
    }

    fn dispatch_with_bus(&mut self, action: Action) {
        if matches!(action, Action::PlayPause | Action::Next | Action::Previous) {
            if self.bus.is_none() {
                self.bus = Connection::session().ok();
            }
            if !dispatch_mpris(action, self.bus.as_ref()) {
                self.bus = Connection::session().ok();
                if !dispatch_mpris(action, self.bus.as_ref()) {
                    spawn_playerctl(action);
                }
            }
        } else {
            dispatch_action(action, self.bus.as_ref());
        }
    }
}

impl ActionSink for FastActionDispatcher {
    fn handle_quad_tap(&mut self) {
        let double_tap = {
            let (lock, cvar) = &*self.tap_state;
            let mut guard = lock.lock().unwrap();
            if guard.pending_gen.is_some() {
                guard.pending_gen = None;
                cvar.notify_all();
                true
            } else {
                guard.next_gen = guard.next_gen.wrapping_add(1);
                guard.pending_gen = Some(guard.next_gen);
                cvar.notify_all();
                false
            }
        };
        if double_tap {
            println!("[INFO] 4-Finger Double Tap -> Next Wallpaper");
            self.dispatch_with_bus(Action::DoubleTap);
        }
    }

    fn send_action(&mut self, action: Action) {
        self.dispatch_with_bus(action);
    }
}

fn runtime_env_vars() -> Vec<(String, String)> {
    let runtime = paths::xdg_runtime_dir();
    let mut vars = Vec::new();
    vars.push((
        "XDG_RUNTIME_DIR".into(),
        runtime.to_string_lossy().into_owned(),
    ));

    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none()
        && let Some(sig) = latest_entry_name(&runtime.join("hypr"), None)
    {
        vars.push(("HYPRLAND_INSTANCE_SIGNATURE".into(), sig));
    }

    if std::env::var_os("WAYLAND_DISPLAY").is_none()
        && let Some(wl) = latest_entry_name(&runtime, Some("wayland-"))
    {
        vars.push(("WAYLAND_DISPLAY".into(), wl));
    }

    let home = paths::home_dir();
    let default_omarchy = if home.join(".local/share/omarchy").is_dir() {
        home.join(".local/share/omarchy")
    } else {
        PathBuf::from("/usr/share/omarchy")
    };
    if std::env::var_os("OMARCHY_PATH").is_none() {
        vars.push((
            "OMARCHY_PATH".into(),
            default_omarchy.to_string_lossy().into_owned(),
        ));
    }
    let old_path = std::env::var("PATH").unwrap_or_default();
    vars.push((
        "PATH".into(),
        format!(
            "{}:{}:{}",
            home.join(".local/bin").display(),
            home.join("Work/bin").display(),
            old_path
        ),
    ));
    vars
}

fn latest_entry_name(dir: &PathBuf, prefix: Option<&str>) -> Option<String> {
    let entries = fs::read_dir(dir).ok()?;
    let mut best: Option<(std::time::SystemTime, String)> = None;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(p) = prefix
            && !name.starts_with(p)
        {
            continue;
        }
        let mt = e
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        if best.as_ref().is_none_or(|(t, _)| mt > *t) {
            best = Some((mt, name));
        }
    }
    best.map(|(_, n)| n)
}

fn spawn_detached(prog: &str, args: &[&str]) {
    let mut cmd = Command::new(prog);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (k, v) in runtime_env_vars() {
        cmd.env(k, v);
    }
    let _ = cmd.spawn();
}

fn dispatch_mpris(action: Action, bus_opt: Option<&Connection>) -> bool {
    let owned_conn;
    let conn = match bus_opt {
        Some(c) => c,
        None => {
            let Ok(c) = Connection::session() else {
                return false;
            };
            owned_conn = c;
            &owned_conn
        }
    };

    let Ok(dbus) = Proxy::new(
        conn,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    ) else {
        return false;
    };

    let Ok(all_names): Result<Vec<String>, _> = dbus.call("ListNames", &()) else {
        return false;
    };
    let all_services: Vec<String> = all_names
        .into_iter()
        .filter(|s| s.starts_with("org.mpris.MediaPlayer2."))
        .collect();
    let non_proxy: Vec<String> = all_services
        .iter()
        .filter(|s| s.as_str() != "org.mpris.MediaPlayer2.playerctld")
        .cloned()
        .collect();
    let services = if non_proxy.is_empty() {
        all_services
    } else {
        non_proxy
    };
    if services.is_empty() {
        return false;
    }

    let mut playing_sonora: Option<String> = None;
    let mut playing_player: Option<String> = None;
    let mut sonora_player: Option<String> = None;
    let mut spotify_player: Option<String> = None;

    for s in &services {
        let lower = s.to_ascii_lowercase();
        if lower.contains(".sonora") && sonora_player.is_none() {
            sonora_player = Some(s.clone());
        } else if lower.contains(".spotify") && spotify_player.is_none() {
            spotify_player = Some(s.clone());
        }
        if let Ok(props) = Proxy::new(
            conn,
            s.as_str(),
            "/org/mpris/MediaPlayer2",
            "org.freedesktop.DBus.Properties",
        ) && let Ok(val) = props.call::<_, _, OwnedValue>(
            "Get",
            &("org.mpris.MediaPlayer2.Player", "PlaybackStatus"),
        ) && let Ok(status) = String::try_from(val)
            && status == "Playing"
        {
            if lower.contains(".sonora") {
                playing_sonora = Some(s.clone());
            } else if playing_player.is_none() {
                playing_player = Some(s.clone());
            }
        }
    }

    let target = playing_sonora
        .or(playing_player)
        .or(sonora_player)
        .or(spotify_player)
        .unwrap_or_else(|| services[0].clone());

    let Ok(player) = Proxy::new(
        conn,
        target.as_str(),
        "/org/mpris/MediaPlayer2",
        "org.mpris.MediaPlayer2.Player",
    ) else {
        return false;
    };
    let method = match action {
        Action::Next => "Next",
        Action::Previous => "Previous",
        Action::PlayPause => "PlayPause",
        _ => return false,
    };
    player.call::<_, _, ()>(method, &()).is_ok()
}

fn spawn_playerctl(action: Action) {
    let arg = match action {
        Action::Next => "next",
        Action::Previous => "previous",
        _ => "play-pause",
    };
    spawn_detached("playerctl", &[arg]);
}

fn dispatch_action(action: Action, bus_opt: Option<&Connection>) {
    let home = paths::home_dir();
    match action {
        Action::PlayPause | Action::Next | Action::Previous => {
            if !dispatch_mpris(action, bus_opt) {
                spawn_playerctl(action);
            }
        }
        Action::SwipeUp => {
            let bin = home.join(".local/bin/omarchy-menu");
            spawn_detached(&bin.to_string_lossy(), &["toggle", "root"]);
        }
        Action::SwipeDown => {
            spawn_detached(
                "hyprctl",
                &[
                    "eval",
                    "local w = hl.get_active_window(); if w and w.fullscreen ~= 0 then hl.dispatch(hl.dsp.window.fullscreen({ mode = 'fullscreen' })) else hl.dispatch(hl.dsp.window.float({ action = 'toggle' })) end",
                ],
            );
        }
        Action::DoubleTap => {
            spawn_detached("omarchy-theme-bg-next", &[]);
        }
        Action::WorkspaceNext => {
            let bin = home.join(".local/bin/omarchy-workspace-switch");
            spawn_detached(&bin.to_string_lossy(), &["next"]);
        }
        Action::WorkspacePrev => {
            let bin = home.join(".local/bin/omarchy-workspace-switch");
            spawn_detached(&bin.to_string_lossy(), &["prev"]);
        }
        Action::Fullscreen => {
            if let Some(hypr) = HyprClient::from_env()
                && hypr
                    .dispatch("hl.dsp.window.fullscreen({ mode = \"fullscreen\" })")
                    .is_ok()
            {
                return;
            }
            spawn_detached(
                "hyprctl",
                &["dispatch", "hl.dsp.window.fullscreen({ mode = \"fullscreen\" })"],
            );
        }
    }
}

pub fn find_touchpad_devices() -> Vec<PathBuf> {
    let mut devices = Vec::new();
    let Ok(content) = fs::read_to_string("/proc/bus/input/devices") else {
        return devices;
    };
    for section in content.split("\n\n") {
        let lower = section.to_ascii_lowercase();
        if !lower.contains("touchpad") {
            continue;
        }
        for line in section.lines() {
            if let Some(handlers) = line.strip_prefix("H: Handlers=") {
                for tok in handlers.split_whitespace() {
                    if let Some(rest) = tok.strip_prefix("event")
                        && !rest.is_empty()
                        && rest.chars().all(|c| c.is_ascii_digit())
                    {
                        let p = PathBuf::from("/dev/input").join(tok);
                        if p.exists() {
                            devices.push(p);
                        }
                    }
                }
            }
        }
    }
    devices
}

#[derive(Default, Clone, Copy)]
struct SlotState {
    id: Option<i32>,
    x: Option<f64>,
    y: Option<f64>,
}

pub struct GestureTracker {
    slots: HashMap<i32, SlotState>,
    current_slot: i32,
    quad_active: bool,
    quad_start_time: f64,
    start_centroid_4: Option<(f64, f64)>,
    max_movement_sq_4: f64,
    gesture_triggered_4: bool,
    last_quad_time: f64,
    last_quad_release_time: f64,

    tri_active: bool,
    start_centroid_3: Option<(f64, f64)>,
    max_movement_sq_3: f64,
    gesture_triggered_3: bool,
    last_tri_release_time: f64,

    curr_abs_x: Option<f64>,
    curr_abs_y: Option<f64>,
    last_trigger_time: f64,
}

impl Default for GestureTracker {
    fn default() -> Self {
        Self {
            slots: HashMap::new(),
            current_slot: 0,
            quad_active: false,
            quad_start_time: 0.0,
            start_centroid_4: None,
            max_movement_sq_4: 0.0,
            gesture_triggered_4: false,
            last_quad_time: 0.0,
            last_quad_release_time: 0.0,
            tri_active: false,
            start_centroid_3: None,
            max_movement_sq_3: 0.0,
            gesture_triggered_3: false,
            last_tri_release_time: 0.0,
            curr_abs_x: None,
            curr_abs_y: None,
            last_trigger_time: 0.0,
        }
    }
}

impl GestureTracker {
    pub fn process_event<S: ActionSink>(
        &mut self,
        event_time: f64,
        ev_type: u16,
        ev_code: u16,
        ev_val: i32,
        sink: &mut S,
    ) {
        if ev_type == EV_ABS {
            match ev_code {
                ABS_MT_SLOT => self.current_slot = ev_val,
                ABS_MT_TRACKING_ID => {
                    self.slots.entry(self.current_slot).or_default().id = Some(ev_val);
                }
                ABS_MT_POSITION_X => {
                    self.slots.entry(self.current_slot).or_default().x = Some(ev_val as f64);
                }
                ABS_MT_POSITION_Y => {
                    self.slots.entry(self.current_slot).or_default().y = Some(ev_val as f64);
                }
                ABS_X => self.curr_abs_x = Some(ev_val as f64),
                ABS_Y => self.curr_abs_y = Some(ev_val as f64),
                _ => {}
            }
        } else if ev_type == EV_KEY {
            if ev_code == BTN_TOOL_QUADTAP {
                if ev_val == 1 {
                    if event_time - self.last_quad_release_time > 0.35 {
                        self.quad_start_time = event_time;
                        self.start_centroid_4 = None;
                        self.max_movement_sq_4 = 0.0;
                        self.gesture_triggered_4 = false;
                    }
                    self.quad_active = true;
                    self.tri_active = false;
                    self.gesture_triggered_3 = true;
                    self.last_quad_time = event_time;
                } else if ev_val == 0 && self.quad_active {
                    self.last_quad_time = event_time;
                    self.last_quad_release_time = event_time;
                    if !self.gesture_triggered_4 && self.start_centroid_4.is_some() {
                        let duration = event_time - self.quad_start_time;
                        let since_last = event_time - self.last_trigger_time;
                        if (MIN_TAP_DURATION_SEC..=MAX_TAP_DURATION_SEC).contains(&duration)
                            && self.max_movement_sq_4 <= MAX_TAP_MOVEMENT_SQ
                            && since_last >= 0.15
                        {
                            sink.handle_quad_tap();
                            self.last_trigger_time = event_time;
                        }
                    }
                    self.quad_active = false;
                }
            } else if ev_code == BTN_TOOL_TRIPLETAP {
                if ev_val == 1 {
                    if !self.quad_active && (event_time - self.last_quad_time > 0.45) {
                        if event_time - self.last_tri_release_time > 0.18 {
                            self.start_centroid_3 = None;
                            self.max_movement_sq_3 = 0.0;
                            self.gesture_triggered_3 = false;
                        }
                        self.tri_active = true;
                    }
                } else if ev_val == 0 {
                    self.tri_active = false;
                    self.last_tri_release_time = event_time;
                }
            }
        } else if ev_type == EV_SYN && ev_code == SYN_REPORT {
            let mut sum_x = 0.0;
            let mut sum_y = 0.0;
            let mut count_x = 0usize;
            let mut count_y = 0usize;
            for s in self.slots.values() {
                if s.id.unwrap_or(-1) != -1 {
                    if let Some(x) = s.x {
                        sum_x += x;
                        count_x += 1;
                    }
                    if let Some(y) = s.y {
                        sum_y += y;
                        count_y += 1;
                    }
                }
            }

            let centroid = if count_x > 0 && count_y > 0 {
                Some((sum_x / count_x as f64, sum_y / count_y as f64))
            } else {
                match (self.curr_abs_x, self.curr_abs_y) {
                    (Some(x), Some(y)) => Some((x, y)),
                    _ => None,
                }
            };

            let Some((cx, cy)) = centroid else {
                return;
            };

            if self.quad_active {
                let (sx, sy) = *self.start_centroid_4.get_or_insert((cx, cy));
                let dx = cx - sx;
                let dy = cy - sy;
                self.max_movement_sq_4 = self.max_movement_sq_4.max(dx * dx + dy * dy);

                if !self.gesture_triggered_4 {
                    let abs_dx = dx.abs();
                    let abs_dy = dy.abs();
                    let since_last = event_time - self.last_trigger_time;
                    if since_last >= MEDIA_SWIPE_COOLDOWN_SEC {
                        if abs_dx >= SWIPE_DISTANCE_THRESHOLD
                            && abs_dx >= SWIPE_DOMINANCE_RATIO * abs_dy
                        {
                            if dx > 0.0 {
                                println!("[INFO] 4-Finger Swipe Right -> Next Track");
                                sink.send_action(Action::Next);
                            } else {
                                println!("[INFO] 4-Finger Swipe Left -> Previous Track");
                                sink.send_action(Action::Previous);
                            }
                            self.gesture_triggered_4 = true;
                            self.last_trigger_time = event_time;
                        } else if abs_dy >= SWIPE_DISTANCE_THRESHOLD
                            && abs_dy >= SWIPE_DOMINANCE_RATIO * abs_dx
                        {
                            if dy < 0.0 {
                                println!("[INFO] 4-Finger Swipe Up -> Omarchy Menu");
                                sink.send_action(Action::SwipeUp);
                            } else {
                                println!("[INFO] 4-Finger Swipe Down -> Toggle Floating");
                                sink.send_action(Action::SwipeDown);
                            }
                            self.gesture_triggered_4 = true;
                            self.last_trigger_time = event_time;
                        }
                    }
                }
            } else if self.tri_active && (event_time - self.last_quad_time > 0.45) {
                let (sx, sy) = *self.start_centroid_3.get_or_insert((cx, cy));
                let dx = cx - sx;
                let dy = cy - sy;
                self.max_movement_sq_3 = self.max_movement_sq_3.max(dx * dx + dy * dy);

                if !self.gesture_triggered_3 {
                    let abs_dx = dx.abs();
                    let abs_dy = dy.abs();
                    let since_last = event_time - self.last_trigger_time;
                    if since_last >= WORKSPACE_SWIPE_COOLDOWN_SEC {
                        if abs_dx >= SWIPE_DISTANCE_THRESHOLD
                            && abs_dx >= SWIPE_DOMINANCE_RATIO * abs_dy
                        {
                            if dx > 0.0 {
                                println!("[INFO] 3-Finger Swipe Right -> Previous Workspace");
                                sink.send_action(Action::WorkspacePrev);
                            } else {
                                println!("[INFO] 3-Finger Swipe Left -> Next Workspace");
                                sink.send_action(Action::WorkspaceNext);
                            }
                            self.gesture_triggered_3 = true;
                            self.last_trigger_time = event_time;
                        } else if abs_dy >= SWIPE_DISTANCE_THRESHOLD
                            && abs_dy >= SWIPE_DOMINANCE_RATIO * abs_dx
                        {
                            if dy < 0.0 {
                                println!("[INFO] 3-Finger Swipe Up -> Fullscreen");
                                sink.send_action(Action::Fullscreen);
                            } else {
                                println!("[INFO] 3-Finger Swipe Down -> Toggle Floating");
                                sink.send_action(Action::SwipeDown);
                            }
                            self.gesture_triggered_3 = true;
                            self.last_trigger_time = event_time;
                        }
                    }
                }
            }
        }
    }
}

static RUNNING: AtomicBool = AtomicBool::new(true);

extern "C" fn handle_signal(_sig: libc::c_int) {
    RUNNING.store(false, Ordering::SeqCst);
}

fn main() {
    unsafe {
        libc::signal(libc::SIGINT, handle_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, handle_signal as *const () as libc::sighandler_t);
    }

    let mut dispatcher = FastActionDispatcher::new();
    let mut last_perm_warn = 0.0_f64;

    while RUNNING.load(Ordering::SeqCst) {
        let touchpads = find_touchpad_devices();
        let Some(dev_path) = touchpads.first() else {
            println!("[INFO] No touchpad found. Waiting...");
            std::thread::sleep(Duration::from_secs(2));
            continue;
        };

        let c_path = match CString::new(dev_path.as_os_str().as_bytes()) {
            Ok(p) => p,
            Err(_) => {
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
        };

        let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
        if fd < 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EACCES) {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs_f64())
                    .unwrap_or(0.0);
                if now - last_perm_warn > 30.0 {
                    eprintln!(
                        "[WARN] Permission denied opening {}. To enable 4-finger tap daemon, add user to 'input' group: sudo usermod -aG input $USER",
                        dev_path.display()
                    );
                    last_perm_warn = now;
                }
                std::thread::sleep(Duration::from_secs(10));
            } else {
                eprintln!("[WARN] Failed to open {}: {err}", dev_path.display());
                std::thread::sleep(Duration::from_secs(5));
            }
            continue;
        }

        println!("[INFO] Monitoring touchpad: {}", dev_path.display());
        let mut tracker = GestureTracker::default();
        let mut buf = [InputEvent {
            tv_sec: 0,
            tv_usec: 0,
            ev_type: 0,
            code: 0,
            value: 0,
        }; 64];
        let event_size = std::mem::size_of::<InputEvent>();

        while RUNNING.load(Ordering::SeqCst) {
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLIN | libc::POLLHUP | libc::POLLERR,
                revents: 0,
            };
            let ret = unsafe { libc::poll(&mut pfd, 1, 1000) };
            if ret < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                eprintln!("[INFO] Touchpad poll error ({err}). Reconnecting in 1s...");
                break;
            }
            if ret == 0 {
                continue;
            }
            if (pfd.revents & (libc::POLLHUP | libc::POLLERR)) != 0 {
                println!("[INFO] Touchpad stream interrupted. Reconnecting in 1s...");
                break;
            }

            loop {
                let n = unsafe {
                    libc::read(
                        fd,
                        buf.as_mut_ptr().cast::<libc::c_void>(),
                        event_size * buf.len(),
                    )
                };
                if n < 0 {
                    let err = std::io::Error::last_os_error();
                    if err.raw_os_error() == Some(libc::EAGAIN)
                        || err.raw_os_error() == Some(libc::EWOULDBLOCK)
                    {
                        break;
                    }
                    println!("[INFO] Touchpad read error ({err}). Reconnecting in 1s...");
                    break;
                }
                if n == 0 {
                    break;
                }
                let count = (n as usize) / event_size;
                for ev in &buf[..count] {
                    let t = (ev.tv_sec as f64) + (ev.tv_usec as f64) / 1_000_000.0;
                    tracker.process_event(t, ev.ev_type, ev.code, ev.value, &mut dispatcher);
                }
            }
        }

        unsafe {
            libc::close(fd);
        }
        if RUNNING.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockSink {
        taps: u32,
        actions: Vec<Action>,
    }

    impl ActionSink for MockSink {
        fn handle_quad_tap(&mut self) {
            self.taps += 1;
        }
        fn send_action(&mut self, action: Action) {
            self.actions.push(action);
        }
    }

    #[test]
    fn parse_handlers_line_finds_event_node() {
        let line = "H: Handlers=event9 mouse1 ";
        let handlers = line.strip_prefix("H: Handlers=").unwrap();
        let ev: Vec<&str> = handlers
            .split_whitespace()
            .filter(|tok| {
                tok.strip_prefix("event")
                    .is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()))
            })
            .collect();
        assert_eq!(ev, vec!["event9"]);
    }

    #[test]
    fn test_quad_tap_and_swipes() {
        let mut tracker = GestureTracker::default();
        let mut sink = MockSink {
            taps: 0,
            actions: Vec::new(),
        };

        // Valid 4-finger tap (100ms, minimal drift)
        tracker.process_event(10.0, EV_ABS, ABS_MT_SLOT, 0, &mut sink);
        tracker.process_event(10.0, EV_ABS, ABS_MT_TRACKING_ID, 1, &mut sink);
        tracker.process_event(10.0, EV_ABS, ABS_MT_POSITION_X, 500, &mut sink);
        tracker.process_event(10.0, EV_ABS, ABS_MT_POSITION_Y, 500, &mut sink);
        tracker.process_event(10.0, EV_KEY, BTN_TOOL_QUADTAP, 1, &mut sink);
        tracker.process_event(10.01, EV_SYN, SYN_REPORT, 0, &mut sink);
        tracker.process_event(10.10, EV_KEY, BTN_TOOL_QUADTAP, 0, &mut sink);
        assert_eq!(sink.taps, 1);

        // 4-finger swipe right (>200px, >0.65s cooldown)
        tracker.process_event(12.0, EV_KEY, BTN_TOOL_QUADTAP, 1, &mut sink);
        tracker.process_event(12.01, EV_ABS, ABS_MT_POSITION_X, 500, &mut sink);
        tracker.process_event(12.01, EV_ABS, ABS_MT_POSITION_Y, 500, &mut sink);
        tracker.process_event(12.01, EV_SYN, SYN_REPORT, 0, &mut sink);
        tracker.process_event(12.05, EV_ABS, ABS_MT_POSITION_X, 750, &mut sink);
        tracker.process_event(12.05, EV_SYN, SYN_REPORT, 0, &mut sink);
        tracker.process_event(12.10, EV_KEY, BTN_TOOL_QUADTAP, 0, &mut sink);
        assert_eq!(sink.actions, vec![Action::Next]);
    }
}
