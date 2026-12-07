use anyhow::Result;
use omarchy_core::io::atomic_write_str;
use omarchy_core::paths;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

pub const DEFAULT_CONFIG_TOML: &str = r#"# ==============================================================================
# Omarchy Screensaver Configuration
# ==============================================================================
# Location: ~/.config/omarchy-screensaver/config.toml
# Reload: Restart screensaver to apply major changes. Themes update dynamically!

[general]
enabled = true
# Modes: clock, matrix, particles, warp, geometry, singularity, terminal, system, visualizer, aurora, cyber_nexus, synthwave, quantum_helix, topography, celestial_orbit, eclipse, ink_flow, rain, auto
mode = "clock"
# When rotation is true, screensaver smoothly cycles through rotation_modes
rotation = false
rotation_interval = 300
rotation_modes = [
    "clock",
    "matrix",
    "particles",
    "warp",
    "geometry",
    "singularity",
    "system",
    "terminal",
    "aurora",
    "visualizer",
    "eclipse",
    "ink_flow",
    "rain",
    "topography",
    "celestial_orbit"
]
# Theme: "auto" (matches active Omarchy theme) or a theme filename in themes/
theme = "auto"

[display]
# Target framerate on AC power
fps = 60
# Multi-monitor mode: "independent", "mirror", "single"
multi_monitor = "independent"
# Background only: lower values reveal the compositor-blurred desktop.
background_opacity = 1.0
# Input handling: dismiss screensaver on interaction
exit_on_mouse_move = true
mouse_move_threshold = 12
exit_on_key_press = true
# OLED burn-in prevention: pure #000000 true black subpixel shutoff & continuous orbital drift
oled_mode = true
burn_in_protection = true

[ambient]
# Ambient / Study desk display settings (omarchy-screensaver-toggle)
# When active as study desk display: ONLY the shortcut will toggle/close it
exit_on_mouse_move = false
mouse_move_threshold = 100
exit_on_key_press = false
exit_on_mouse_click = false

[performance]
# Profile: "low" (20-30 FPS, minimal effects), "balanced" (30-60 FPS), "high" (60 FPS, richer)
profile = "balanced"

[battery]
# Automatically reduce framerate and particle density when running on battery
auto_detect = true
reduce_fps = true
battery_fps = 30
particle_multiplier = 0.5

[clock]
format_24h = true
show_seconds = false
show_date = true
show_system_info = true
colon_blink = true

[particles]
count = 160
speed = 0.18
connection_distance = 120
particle_size = 1.8
glow = true

[terminal]
cursor_blink_rate = 0.55
show_real_metrics = true
event_interval = 3.5
max_log_lines = 12

[system]
graph_history_points = 50
update_interval = 0.5

[visualizer]
style = "spectrum"
bar_count = 36
auto_switch_on_play = true
fallback_mode = "clock"
smoothing = "cava"
monstercat = 1.0
gravity = 120.0
noise_reduction = 85.0
waves = false

[aurora]
speed = 0.25
wave_count = 4
dust_count = 60

[matrix]
speed = 1.0
rain_length = 24
density = 0.85
font_size = 14

[warp]
star_count = 450
warp_speed = 1.2
streak_length = 1.0

[geometry]
shape = "tesseract"
rotation_speed = 0.6
line_width = 1.6
glow = true

[singularity]
particle_count = 350
swirl_speed = 1.0
disk_tilt = 0.45
beaming = true
"#;

#[derive(Clone, Debug)]
pub struct Config {
    pub raw_toml: String,
    // [general]
    pub enabled: bool,
    pub mode: String,
    pub rotation: bool,
    pub rotation_interval: u64,
    pub rotation_modes: Vec<String>,
    pub theme: String,

    // [display]
    pub fps: u32,
    pub multi_monitor: String,
    pub background_opacity: f64,
    pub exit_on_mouse_move: bool,
    pub mouse_move_threshold: f64,
    pub exit_on_key_press: bool,
    pub oled_mode: bool,
    pub burn_in_protection: bool,

    // [ambient]
    pub ambient_exit_on_mouse_move: bool,
    pub ambient_mouse_move_threshold: f64,
    pub ambient_exit_on_key_press: bool,
    pub ambient_exit_on_mouse_click: bool,

    // [performance]
    pub profile: String,

    // [battery]
    pub battery_auto_detect: bool,
    pub battery_reduce_fps: bool,
    pub battery_fps: u32,
    pub particle_multiplier: f64,

    // [clock]
    pub clock_format_24h: bool,
    pub clock_show_seconds: bool,
    pub clock_show_date: bool,
    pub clock_show_system_info: bool,
    pub clock_colon_blink: bool,

    // [particles]
    pub particles_count: usize,
    pub particles_speed: f64,
    pub particles_connection_distance: f64,
    pub particles_size: f64,
    pub particles_glow: bool,

    // [terminal]
    pub terminal_cursor_blink_rate: f64,
    pub terminal_show_real_metrics: bool,
    pub terminal_event_interval: f64,
    pub terminal_max_log_lines: usize,

    // [system]
    pub system_graph_history_points: usize,
    pub system_update_interval: f64,

    // [visualizer]
    pub visualizer_style: String,
    pub visualizer_bar_count: usize,
    pub visualizer_auto_switch_on_play: bool,
    pub visualizer_fallback_mode: String,
    pub visualizer_smoothing: String,
    pub visualizer_monstercat: f64,
    pub visualizer_gravity: f64,
    pub visualizer_noise_reduction: f64,
    pub visualizer_waves: bool,
    pub visualizer_particles: bool,
    pub visualizer_shockwaves: bool,
    pub visualizer_wave_ribbon: bool,
    pub visualizer_light_beams: bool,
    pub visualizer_mirrored: bool,
    pub visualizer_bass_bounce: bool,
    pub visualizer_radial_core: bool,

    // [aurora]
    pub aurora_speed: f64,
    pub aurora_wave_count: usize,
    pub aurora_dust_count: usize,

    // [matrix]
    pub matrix_speed: f64,
    pub matrix_rain_length: usize,
    pub matrix_density: f64,
    pub matrix_font_size: usize,

    // [warp]
    pub warp_star_count: usize,
    pub warp_speed: f64,
    pub warp_streak_length: f64,

    // [geometry]
    pub geometry_shape: String,
    pub geometry_rotation_speed: f64,
    pub geometry_line_width: f64,
    pub geometry_glow: bool,

    // [singularity]
    pub singularity_particle_count: usize,
    pub singularity_swirl_speed: f64,
    pub singularity_disk_tilt: f64,
    pub singularity_beaming: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self::from_toml_str("")
    }
}

impl Config {
    pub fn config_dir() -> PathBuf {
        paths::xdg_config_home().join("omarchy-screensaver")
    }

    pub fn config_file() -> PathBuf {
        Self::config_dir().join("config.toml")
    }

    pub fn themes_dir() -> PathBuf {
        Self::config_dir().join("themes")
    }

    pub fn logs_dir() -> PathBuf {
        Self::config_dir().join("logs")
    }

    pub fn backups_dir() -> PathBuf {
        Self::config_dir().join("backups")
    }

    pub fn pid_file() -> PathBuf {
        Self::config_dir().join("screensaver.pid")
    }

    pub fn ensure_defaults() -> Result<()> {
        for d in [
            Self::config_dir(),
            Self::themes_dir(),
            Self::logs_dir(),
            Self::backups_dir(),
        ] {
            fs::create_dir_all(d)?;
        }
        let cfg = Self::config_file();
        if !cfg.exists() {
            atomic_write_str(&cfg, DEFAULT_CONFIG_TOML)?;
        }
        Ok(())
    }

    pub fn load(path: Option<&std::path::Path>) -> Self {
        let target = path.map(PathBuf::from).unwrap_or_else(Self::config_file);
        if !target.exists() {
            let _ = Self::ensure_defaults();
        }
        let raw = fs::read_to_string(&target).unwrap_or_default();
        Self::from_toml_str(&raw)
    }

    pub fn try_load(path: &std::path::Path) -> Result<Self> {
        let raw = fs::read_to_string(path)?;
        let _: toml::Value = toml::from_str(&raw)?;
        Ok(Self::from_toml_str(&raw))
    }

    pub fn from_toml_str(raw: &str) -> Self {
        let table: toml::Value = toml::from_str(raw)
            .unwrap_or_else(|_| toml::Value::Table(Default::default()));
        let sec = |name: &str| -> &toml::map::Map<String, toml::Value> {
            static EMPTY: std::sync::LazyLock<toml::map::Map<String, toml::Value>> =
                std::sync::LazyLock::new(toml::map::Map::new);
            table
                .get(name)
                .and_then(|v| v.as_table())
                .unwrap_or(&EMPTY)
        };
        let get_bool = |m: &toml::map::Map<String, toml::Value>, k: &str, d: bool| {
            m.get(k).and_then(|v| v.as_bool()).unwrap_or(d)
        };
        let get_int = |m: &toml::map::Map<String, toml::Value>, k: &str, d: i64| {
            m.get(k).and_then(|v| v.as_integer()).unwrap_or(d)
        };
        let get_f64 = |m: &toml::map::Map<String, toml::Value>, k: &str, d: f64| {
            m.get(k)
                .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
                .unwrap_or(d)
        };
        let get_str = |m: &toml::map::Map<String, toml::Value>, k: &str, d: &str| {
            m.get(k)
                .and_then(|v| v.as_str())
                .map(ToString::to_string)
                .unwrap_or_else(|| d.to_string())
        };

        let general_sec = sec("general");
        let disp = sec("display");
        let amb = sec("ambient");
        let perf = sec("performance");
        let bat = sec("battery");
        let clk = sec("clock");
        let part = sec("particles");
        let term = sec("terminal");
        let sys_sec = sec("system");
        let vis = sec("visualizer");
        let aur = sec("aurora");
        let mat = sec("matrix");
        let wrp = sec("warp");
        let geo = sec("geometry");
        let sing = sec("singularity");

        let default_rot_modes: Vec<String> = [
            "clock",
            "matrix",
            "particles",
            "warp",
            "geometry",
            "singularity",
            "system",
            "terminal",
            "aurora",
            "visualizer",
            "cyber_nexus",
            "synthwave",
            "quantum_helix",
            "topography",
            "celestial_orbit",
            "eclipse",
            "ink_flow",
            "rain",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();

        let rotation_modes = general_sec
            .get("rotation_modes")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(ToString::to_string))
                    .collect()
            })
            .unwrap_or(default_rot_modes);

        let mut cfg = Self {
            raw_toml: raw.to_string(),
            enabled: get_bool(general_sec, "enabled", true),
            mode: get_str(general_sec, "mode", "clock"),
            rotation: get_bool(general_sec, "rotation", false),
            rotation_interval: get_int(general_sec, "rotation_interval", 300).max(1) as u64,
            rotation_modes,
            theme: get_str(general_sec, "theme", "auto"),

            fps: get_int(disp, "fps", 60).clamp(1, 240) as u32,
            multi_monitor: get_str(disp, "multi_monitor", "independent"),
            background_opacity: get_f64(disp, "background_opacity", 1.0).clamp(0.0, 1.0),
            exit_on_mouse_move: get_bool(disp, "exit_on_mouse_move", true),
            mouse_move_threshold: get_f64(disp, "mouse_move_threshold", 12.0),
            exit_on_key_press: get_bool(disp, "exit_on_key_press", true),
            oled_mode: get_bool(disp, "oled_mode", true),
            burn_in_protection: get_bool(disp, "burn_in_protection", true),

            ambient_exit_on_mouse_move: get_bool(amb, "exit_on_mouse_move", false),
            ambient_mouse_move_threshold: get_f64(amb, "mouse_move_threshold", 100.0),
            ambient_exit_on_key_press: get_bool(amb, "exit_on_key_press", false),
            ambient_exit_on_mouse_click: get_bool(amb, "exit_on_mouse_click", false),

            profile: get_str(perf, "profile", "balanced"),

            battery_auto_detect: get_bool(bat, "auto_detect", true),
            battery_reduce_fps: get_bool(bat, "reduce_fps", true),
            battery_fps: get_int(bat, "battery_fps", 30).clamp(1, 120) as u32,
            particle_multiplier: get_f64(bat, "particle_multiplier", 0.5),

            clock_format_24h: get_bool(clk, "format_24h", true),
            clock_show_seconds: get_bool(clk, "show_seconds", false),
            clock_show_date: get_bool(clk, "show_date", true),
            clock_show_system_info: get_bool(clk, "show_system_info", true),
            clock_colon_blink: get_bool(clk, "colon_blink", true),

            particles_count: get_int(part, "count", 160).max(1) as usize,
            particles_speed: get_f64(part, "speed", 0.18),
            particles_connection_distance: get_f64(part, "connection_distance", 120.0),
            particles_size: get_f64(part, "particle_size", 1.8),
            particles_glow: get_bool(part, "glow", true),

            terminal_cursor_blink_rate: get_f64(term, "cursor_blink_rate", 0.55),
            terminal_show_real_metrics: get_bool(term, "show_real_metrics", true),
            terminal_event_interval: get_f64(term, "event_interval", 3.5),
            terminal_max_log_lines: get_int(term, "max_log_lines", 12).max(1) as usize,

            system_graph_history_points: get_int(sys_sec, "graph_history_points", 50).max(5)
                as usize,
            system_update_interval: get_f64(sys_sec, "update_interval", 0.5),

            visualizer_style: get_str(vis, "style", "spectrum"),
            visualizer_bar_count: get_int(vis, "bar_count", 40).max(8) as usize,
            visualizer_auto_switch_on_play: get_bool(vis, "auto_switch_on_play", true),
            visualizer_fallback_mode: get_str(vis, "fallback_mode", "selected"),
            visualizer_smoothing: get_str(vis, "smoothing", "cava").to_lowercase(),
            visualizer_monstercat: get_f64(vis, "monstercat", 1.0),
            visualizer_gravity: get_f64(vis, "gravity", 120.0),
            visualizer_noise_reduction: get_f64(vis, "noise_reduction", 85.0),
            visualizer_waves: get_bool(vis, "waves", false),
            visualizer_particles: get_bool(vis, "particles", true),
            visualizer_shockwaves: get_bool(vis, "shockwaves", true),
            visualizer_wave_ribbon: get_bool(vis, "wave_ribbon", true),
            visualizer_light_beams: get_bool(vis, "light_beams", true),
            visualizer_mirrored: get_bool(vis, "mirrored", true),
            visualizer_bass_bounce: get_bool(vis, "bass_bounce", true),
            visualizer_radial_core: get_bool(vis, "radial_core", true),

            aurora_speed: get_f64(aur, "speed", 0.25),
            aurora_wave_count: get_int(aur, "wave_count", 4).max(1) as usize,
            aurora_dust_count: get_int(aur, "dust_count", 60).max(0) as usize,

            matrix_speed: get_f64(mat, "speed", 1.0),
            matrix_rain_length: get_int(mat, "rain_length", 24).max(1) as usize,
            matrix_density: get_f64(mat, "density", 0.85),
            matrix_font_size: get_int(mat, "font_size", 14).max(6) as usize,

            warp_star_count: get_int(wrp, "star_count", 450).max(10) as usize,
            warp_speed: get_f64(wrp, "warp_speed", 1.2),
            warp_streak_length: get_f64(wrp, "streak_length", 1.0),

            geometry_shape: get_str(geo, "shape", "tesseract"),
            geometry_rotation_speed: get_f64(geo, "rotation_speed", 0.6),
            geometry_line_width: get_f64(geo, "line_width", 1.6),
            geometry_glow: get_bool(geo, "glow", true),

            singularity_particle_count: get_int(sing, "particle_count", 350).max(10) as usize,
            singularity_swirl_speed: get_f64(sing, "swirl_speed", 1.0),
            singularity_disk_tilt: get_f64(sing, "disk_tilt", 0.45),
            singularity_beaming: get_bool(sing, "beaming", true),
        };

        if cfg.profile == "low" {
            cfg.fps = cfg.fps.min(30);
            cfg.particles_count = (cfg.particles_count as f64 * 0.5) as usize;
            cfg.aurora_wave_count = 2;
            cfg.aurora_dust_count = 30;
            cfg.warp_star_count = (cfg.warp_star_count as f64 * 0.5) as usize;
            cfg.singularity_particle_count =
                (cfg.singularity_particle_count as f64 * 0.5) as usize;
        } else if cfg.profile == "high" {
            cfg.fps = cfg.fps.max(60);
            cfg.particles_count = (cfg.particles_count as f64 * 1.3) as usize;
            cfg.aurora_wave_count = 5;
            cfg.warp_star_count = (cfg.warp_star_count as f64 * 1.3) as usize;
            cfg.singularity_particle_count =
                (cfg.singularity_particle_count as f64 * 1.3) as usize;
        }

        cfg
    }
}

pub fn load_toml_string_map(path: &std::path::Path) -> HashMap<String, String> {
    let Ok(text) = fs::read_to_string(path) else {
        return HashMap::new();
    };
    let Ok(val) = toml::from_str::<toml::Value>(&text) else {
        return HashMap::new();
    };
    let mut out = HashMap::new();
    let table = val
        .get("colors")
        .and_then(|v| v.as_table())
        .or_else(|| val.as_table());
    if let Some(map) = table {
        for (k, v) in map {
            if let Some(s) = v.as_str() {
                out.insert(k.clone(), s.to_string());
            }
        }
    }
    out
}
