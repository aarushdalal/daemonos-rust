use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::{BaseModeState, FONT_MONO};
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::ThemePalette;
use cairo::Context;
use chrono::Local;
use pango::Weight;

const PERIODIC_LOGS: &[&str] = &[
    "[IDLE] Session idle threshold verified (150s). Wayland compositor guarded.",
    "[DSP] Audiophile headroom verified (-8.0 dB). True-peak limiter active.",
    "[SYNC] Rclone cloud backup engine heartbeat: Google Drive synchronized.",
    "[WAYLAND] Layer-shell surfaces synchronized with Hyprland 0.56.2.",
    "[THERMAL] AMD Cezanne Vega mobile IGP operating at nominal temperature.",
    "[ENTROPY] Linux kernel cryptographic pool health: 4096 bits available.",
    "[NETWORK] Wireless link wlp1s0 RSSI -42 dBm. Zero frame drops recorded.",
    "[SECURITY] Wayland session lock ready. PAM authentication daemon armed.",
    "[POWER] Dynamic frequency governor: Ryzen 7 PRO 5850U balanced profile.",
    "[AUDIO] WirePlumber BlueZ session locked to high-bitrate A2DP AAC codec.",
    "[MEM] Slab memory allocator reclaim scan passed. Zero memory pressure.",
    "[GPU] Mesa RADV driver Vulkan 1.3 pipeline caches warmed and valid.",
];

#[derive(Clone)]
struct TermMetrics {
    user: String,
    hostname: String,
    kernel: String,
    ac_online: bool,
    cpu_percent: f64,
    cpu_model: String,
    cpu_freq_avg_ghz: f64,
    gpu_percent: f64,
    gpu_name: String,
    gpu_clock_mhz: f64,
    gpu_temp_c: f64,
    cpu_power_w: f64,
    gpu_power_w: f64,
    soc_power_w: f64,
    bat_power_w: f64,
    mem_used_gib: f64,
    mem_total_gib: f64,
    mem_percent: f64,
    swap_used_gib: f64,
    battery_percent: i64,
    battery_status: String,
    net_rx_rate: f64,
    net_tx_rate: f64,
    primary_net_iface: String,
    uptime_str: String,
}

pub struct TerminalMode {
    base: BaseModeState,
    metrics: Option<TermMetrics>,
    log_entries: Vec<String>,
    last_log_time: f64,
    next_log_idx: usize,
    fade_in: f64,
}

impl TerminalMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        Self {
            base: BaseModeState::new(theme, config, monitor_index),
            metrics: None,
            log_entries: vec![
                "[BOOT] Omarchy workstation diagnostic engine initialized.".into(),
                "[INIT] Querying /proc and /sys kernel telemetry buffers...".into(),
                "[LOAD] Initializing Wayland direct-scanout layer shell...".into(),
            ],
            last_log_time: 0.0,
            next_log_idx: 0,
            fade_in: 0.0,
        }
    }
}

impl ScreensaverMode for TerminalMode {
    fn target_fps(&self) -> u32 {
        15
    }

    fn update(&mut self, dt: f64, metrics: Option<&SystemMetrics>, _media: Option<&MediaInfo>) {
        self.base.update_base(dt);
        if let Some(m) = metrics {
            self.metrics = Some(TermMetrics {
                user: m.user.clone(),
                hostname: m.hostname.clone(),
                kernel: m.kernel.clone(),
                ac_online: m.ac_online,
                cpu_percent: m.cpu_percent,
                cpu_model: m.cpu_model.clone(),
                cpu_freq_avg_ghz: m.cpu_freq_avg_ghz,
                gpu_percent: m.gpu_percent,
                gpu_name: m.gpu_name.clone(),
                gpu_clock_mhz: m.gpu_clock_mhz,
                gpu_temp_c: m.gpu_temp_c,
                cpu_power_w: m.cpu_power_w,
                gpu_power_w: m.gpu_power_w,
                soc_power_w: m.soc_power_w,
                bat_power_w: m.bat_power_w,
                mem_used_gib: m.mem_used_gib,
                mem_total_gib: m.mem_total_gib,
                mem_percent: m.mem_percent,
                swap_used_gib: m.swap_used_gib,
                battery_percent: m.battery_percent,
                battery_status: m.battery_status.clone(),
                net_rx_rate: m.net_rx_rate,
                net_tx_rate: m.net_tx_rate,
                primary_net_iface: m.primary_net_iface.clone(),
                uptime_str: m.uptime_str.clone(),
            });
        }
        if self.fade_in < 1.0 {
            self.fade_in = (self.fade_in + dt * 1.5).min(1.0);
        }
        if self.base.time - self.last_log_time > self.base.config.terminal_event_interval {
            self.last_log_time = self.base.time;
            let msg = PERIODIC_LOGS[self.next_log_idx % PERIODIC_LOGS.len()];
            self.next_log_idx += 1;
            let cur_time = Local::now().format("%H:%M:%S");
            self.log_entries.push(format!("[{cur_time}] {msg}"));
            if self.log_entries.len() > self.base.config.terminal_max_log_lines {
                self.log_entries.remove(0);
            }
        }
    }

    fn update_theme(&mut self, theme: &ThemePalette) {
        self.base.update_theme(theme);
    }

    fn update_config(&mut self, config: &Config) {
        self.base.update_config(config);
    }

    fn render(&mut self, cr: &Context, width: i32, height: i32, _scale: f64) {
        self.base.clear_background(cr, width, height);
        let fade = self.fade_in * self.base.luminance_factor;
        let (w, h) = (width as f64, height as f64);

        let stream_w = (w * 0.88).min(1100.0);
        let visible_start = self.log_entries.len().saturating_sub(6);
        let visible_logs = &self.log_entries[visible_start..];
        let total_lines = 1.4
            + 5.0
            + if self.metrics.is_some() { 7.5 } else { 0.0 }
            + 0.5
            + 1.1
            + visible_logs.len() as f64
            + 1.0;

        let mut font_size = (w * 0.009).clamp(11.0, 14.0);
        let panel_pad_x = (stream_w * 0.03).clamp(18.0, 28.0);
        let panel_pad_y = (h * 0.03).clamp(14.0, 24.0);
        let max_panel_h = (h * 0.86).max(180.0);
        while font_size > 8.0 && (total_lines * (font_size * 1.85) + panel_pad_y * 2.0) > max_panel_h
        {
            font_size = (font_size - 0.5).max(8.0);
        }
        let line_spacing = (font_size * 1.85)
            .min((max_panel_h - panel_pad_y * 2.0) / total_lines.max(1.0));
        let panel_h = total_lines * line_spacing + panel_pad_y * 2.0;

        let margin_x = panel_pad_x + 12.0;
        let margin_y = panel_pad_y + 12.0;
        let base_x = (w - stream_w) * 0.5 + self.base.burn_x + self.base.jitter_x;
        let base_y =
            ((h - panel_h) * 0.45).max(margin_y) + self.base.burn_y + self.base.jitter_y;
        let start_x = base_x.clamp(margin_x, (w - stream_w - margin_x).max(margin_x));
        let start_y = base_y.clamp(margin_y, (h - panel_h - margin_y).max(margin_y));
        let mut cur_y = start_y;

        let (user, host, kernel, ac_online) = match &self.metrics {
            Some(m) => (
                m.user.as_str(),
                m.hostname.as_str(),
                m.kernel.as_str(),
                m.ac_online,
            ),
            None => ("user", "omarchy", "linux", true),
        };

        self.base.draw_glass_box(
            cr,
            start_x - panel_pad_x,
            start_y - panel_pad_y,
            stream_w + panel_pad_x * 2.0,
            panel_h,
            16.0,
            0.78 * self.fade_in,
            0.24,
        );

        let header_text = format!(
            "// OMARCHY_TELEMETRY_STREAM :: {user}@{host} [PID {}]",
            self.base.monitor_index
        );
        let hac = self.base.oled_color(self.base.theme.text_accent_color(fade * 0.95), 1.0);
        self.base.draw_text(
            cr,
            &header_text,
            start_x,
            cur_y,
            FONT_MONO,
            font_size * 0.95,
            hac,
            "left",
            Weight::Bold,
            false,
            Some(stream_w),
            true,
            false,
            0.74,
        );
        cur_y += line_spacing * 1.4;

        let checks = [
            ("KERNEL", format!("Linux {kernel} (x86_64)")),
            ("WAYLAND", "Hyprland 0.56.2 [COMPOSITOR ONLINE]".into()),
            ("AUDIO", "PipeWire 1.6.8 + EasyEffects 8.2.8 [AUDIOPHILE DSP]".into()),
            ("STORAGE", "/dev/mapper/omarchy_root [NVMe RW VALID]".into()),
            ("POWER", format!("AC Online: {}", if ac_online { "True" } else { "False" })),
        ];

        let mut check_prefix_w = 0.0_f64;
        for (label, _) in &checks {
            let tag = format!("[{label:<8}]");
            let (mw, _) = self.base.measure_text(cr, &tag, FONT_MONO, font_size, Weight::Medium, None);
            check_prefix_w = check_prefix_w.max(mw);
        }
        let col1_x = start_x + (font_size * 1.55).max(18.0);
        let mut col2_offset = (col1_x - start_x) + check_prefix_w + font_size * 1.1;

        let stats: Vec<(&'static str, String)> = if let Some(ref m) = self.metrics {
            let bar_len = 18_usize;
            let filled = ((m.cpu_percent / 100.0) * bar_len as f64) as usize;
            let filled = filled.min(bar_len);
            let bar_str = format!("{}{}", "■".repeat(filled), "·".repeat(bar_len - filled));
            let fmt_rate = |r: f64| {
                if r >= 1024.0 * 1024.0 {
                    format!("{:.1} MB/s", r / (1024.0 * 1024.0))
                } else {
                    format!("{:.0} KB/s", r / 1024.0)
                }
            };
            let g_filled = (((m.gpu_percent / 100.0) * bar_len as f64) as usize).min(bar_len);
            let g_bar = format!("{}{}", "■".repeat(g_filled), "·".repeat(bar_len - g_filled));
            vec![
                ("CPU LOAD", format!("{:04.1}%  [{bar_str}]  {} ({:.2} GHz)", m.cpu_percent, m.cpu_model, m.cpu_freq_avg_ghz)),
                ("GPU LOAD", format!("{:04.1}%  [{g_bar}]  {} ({:.0} MHz, {:.0}°C)", m.gpu_percent, m.gpu_name, m.gpu_clock_mhz, m.gpu_temp_c)),
                ("POWER DRAW", format!("CPU {:.1}W   │   GPU {:.1}W   │   SoC {:.1}W   │   BAT {:.1}W", m.cpu_power_w, m.gpu_power_w, m.soc_power_w, m.bat_power_w)),
                ("MEMORY", format!("{:.1} / {:.1} GiB ({:.1}%)   │   SWAP {:.1}G", m.mem_used_gib, m.mem_total_gib, m.mem_percent, m.swap_used_gib)),
                ("BATTERY", format!("{}% [{}, AC={}]", m.battery_percent, m.battery_status, if m.ac_online { "ONLINE" } else { "OFFLINE" })),
                ("NETWORK", format!("RX {}   │   TX {}   ({})", fmt_rate(m.net_rx_rate), fmt_rate(m.net_tx_rate), m.primary_net_iface)),
                ("UPTIME", m.uptime_str.clone()),
            ]
        } else {
            Vec::new()
        };

        if !stats.is_empty() {
            let mut stat_prefix_w = 0.0_f64;
            for (k, _) in &stats {
                let tag = format!("{k:<10} →");
                let (mw, _) = self.base.measure_text(cr, &tag, FONT_MONO, font_size, Weight::Normal, None);
                stat_prefix_w = stat_prefix_w.max(mw);
            }
            col2_offset = col2_offset.max((col1_x - start_x) + stat_prefix_w + font_size * 1.1);
        }

        let col2_x = start_x + col2_offset;
        let col2_max_w = (stream_w - col2_offset - 4.0).max(120.0);

        let c_acc95 = self.base.oled_color(self.base.theme.text_accent_color(fade * 0.95), 1.0);
        let c_acc90 = self.base.oled_color(self.base.theme.text_accent_color(fade * 0.90), 1.0);
        let c_sec92 = self.base.oled_color(self.base.theme.text_secondary_color(fade * 0.92), 1.0);

        for (label, desc) in &checks {
            self.base.draw_text(cr, "✓", start_x, cur_y, FONT_MONO, font_size, c_acc95, "left", Weight::Bold, false, None, true, false, 0.74);
            self.base.draw_text(cr, &format!("[{label:<8}]"), col1_x, cur_y, FONT_MONO, font_size, c_acc90, "left", Weight::Medium, false, None, true, false, 0.74);
            self.base.draw_text(cr, &format!(":: {desc}"), col2_x, cur_y, FONT_MONO, font_size, c_sec92, "left", Weight::Normal, false, Some(col2_max_w), true, false, 0.74);
            cur_y += line_spacing;
        }
        cur_y += line_spacing * 0.5;

        if !stats.is_empty() {
            let c_mut = self.base.oled_color(self.base.theme.text_muted_color(fade * 0.95), 1.0);
            let c_pri = self.base.oled_color(self.base.theme.text_primary_color(fade * 0.95), 1.0);
            for (k, v) in &stats {
                self.base.draw_text(cr, &format!("{k:<10} →"), col1_x, cur_y, FONT_MONO, font_size, c_mut, "left", Weight::Normal, false, None, true, false, 0.74);
                self.base.draw_text(cr, v, col2_x, cur_y, FONT_MONO, font_size, c_pri, "left", Weight::Normal, false, Some(col2_max_w), true, false, 0.74);
                cur_y += line_spacing;
            }
        }
        cur_y += line_spacing * 0.5;

        let c_sacc = self.base.oled_color(self.base.theme.text_secondary_accent_color(fade * 0.90), 1.0);
        self.base.draw_text(cr, "// EVENT_LOG_STREAM", start_x, cur_y, FONT_MONO, font_size * 0.90, c_sacc, "left", Weight::Bold, false, None, true, false, 0.74);
        cur_y += line_spacing * 1.1;

        let nlogs = visible_logs.len().max(1);
        for (i, log) in visible_logs.iter().enumerate() {
            let depth_alpha = (0.70 + 0.30 * ((i + 1) as f64 / nlogs as f64)) * fade;
            let lc = self.base.oled_color(self.base.theme.text_secondary_color(depth_alpha), 1.0);
            self.base.draw_text(cr, log, start_x + 22.0, cur_y, FONT_MONO, font_size * 0.92, lc, "left", Weight::Normal, false, Some(stream_w - 26.0), true, false, 0.74);
            cur_y += line_spacing;
        }

        let cursor_vis = ((self.base.time / self.base.config.terminal_cursor_blink_rate) as i64 % 2) == 0;
        if cursor_vis {
            self.base.draw_text(cr, "❯ █", start_x, cur_y + 4.0, FONT_MONO, font_size, c_acc95, "left", Weight::Normal, false, None, true, false, 0.74);
        }
    }
}
