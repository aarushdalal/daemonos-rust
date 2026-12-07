use crate::config::Config;
use crate::metrics::{SsdSmartInfo, SystemMetrics};
use crate::modes::base::{BaseModeState, FONT_MONO};
use crate::modes::studio::{smooth_path, TAU};
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::{with_alpha, Rgba, ThemePalette};
use cairo::{Context, LineCap};
use chrono::Local;
use pango::Weight;
use std::f64::consts::PI;

const SWEEP_DURATION: f64 = 3.15;

#[derive(Clone, Default)]
struct CockpitMetrics {
    cpu_percent: f64,
    gpu_percent: f64,
    mem_percent: f64,
    cpu_temp_c: f64,
    cpu_temp_valid: bool,
    disk_percent: f64,
    load_1m_percent: f64,
    battery_percent: i64,
    has_battery: bool,
    battery_status: String,
    ac_online: bool,
    cpu_per_core: Vec<f64>,
    cpu_cores: usize,
    cpu_freq_avg_ghz: f64,
    cpu_model: String,
    cpu_governor: String,
    has_gpu: bool,
    gpu_clock_mhz: f64,
    gpu_temp_c: f64,
    gpu_vram_used_mib: f64,
    gpu_vram_total_mib: f64,
    gpu_vram_percent: f64,
    mem_used_gib: f64,
    mem_total_gib: f64,
    mem_avail_gib: f64,
    swap_used_gib: f64,
    swap_total_gib: f64,
    swap_percent: f64,
    disk_free_gib: f64,
    disk_used_gib: f64,
    disk_total_gib: f64,
    nvme_temp_c: f64,
    nvme_temp_valid: bool,
    disk_today_read_bytes: Option<u64>,
    disk_today_write_bytes: Option<u64>,
    disk_today_partial: bool,
    disk_read_mb_s: f64,
    disk_read_iops: f64,
    disk_write_mb_s: f64,
    disk_write_iops: f64,
    ssd_smart: SsdSmartInfo,
    power_sensor_valid: bool,
    cpu_power_w: f64,
    cpu_volt_v: f64,
    cpu_current_a: f64,
    gpu_power_w: f64,
    gpu_volt_v: f64,
    gpu_current_a: f64,
    soc_power_w: f64,
    soc_volt_v: f64,
    soc_current_a: f64,
    ram_power_w: f64,
    ram_volt_v: f64,
    ram_current_a: f64,
    ram_speed_gbs: f64,
    bat_volt_v: f64,
    bat_current_a: f64,
    bat_power_w: f64,
    net_rx_rate: f64,
    net_tx_rate: f64,
    primary_net_iface: String,
    cpu_history: Vec<f64>,
    gpu_history: Vec<f64>,
    net_rx_history: Vec<f64>,
    net_tx_history: Vec<f64>,
    pressure_cpu: Option<f64>,
    pressure_memory: Option<f64>,
    pressure_io: Option<f64>,
    kernel: String,
    load_avg: String,
    procs_str: String,
    uptime_str: String,
    user: String,
    hostname: String,
}

#[derive(Clone, Copy)]
enum Role {
    Body,
    Muted,
    Accent,
    Secondary,
    Default,
}

pub struct SystemDashboardMode {
    base: BaseModeState,
    startup_delay: f64,
    metrics: Option<CockpitMetrics>,
    fade_in: f64,
    values: [f64; 7], // cpu, gpu, mem, temp, disk, load, battery
    peaks: [[f64; 2]; 3], // cpu, gpu, mem
    cores: Vec<f64>,
    cached_sec: i64,
    clock_str: String,
    date_str: String,
}

impl SystemDashboardMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        let startup_delay = std::env::var("OMARCHY_SCREENSAVER_STARTUP_DELAY")
            .ok()
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0)
            .clamp(0.0, 5.0);
        Self {
            base: BaseModeState::new(theme, config, monitor_index),
            startup_delay,
            metrics: None,
            fade_in: 0.0,
            values: [0.0; 7],
            peaks: [[0.0, 0.0]; 3],
            cores: Vec::new(),
            cached_sec: -1,
            clock_str: String::new(),
            date_str: String::new(),
        }
    }

    fn startup_offset(key: usize) -> f64 {
        match key {
            0 => 0.0,  // cpu
            1 => 0.28, // gpu
            2 => 0.56, // mem
            3 => 1.35, // temp
            4 => 1.65, // disk
            5 => 1.95, // load
            _ => 2.25, // battery
        }
    }

    fn startup_complete(&self) -> bool {
        self.base.time >= self.startup_delay + 2.25 + SWEEP_DURATION
    }

    fn instrument_phase(&self, key: usize) -> &'static str {
        let elapsed = self.base.time - self.startup_delay - Self::startup_offset(key);
        if elapsed < 0.0 {
            "WAITING"
        } else if elapsed < SWEEP_DURATION {
            "CHECK"
        } else {
            "LIVE"
        }
    }

    fn startup_caption(&self) -> &'static str {
        if self.startup_complete() {
            return "LIVE TELEMETRY  /  MEASURED UTILIZATION";
        }
        let elapsed = self.base.time - self.startup_delay;
        if elapsed < 0.28 {
            "SYSTEM STARTUP  /  PROCESSOR INITIALIZING"
        } else if elapsed < 0.56 {
            "SYSTEM STARTUP  /  GRAPHICS INITIALIZING"
        } else if elapsed < 1.35 {
            "SYSTEM STARTUP  /  MEMORY INITIALIZING"
        } else if elapsed < 2.55 {
            "SYSTEM STARTUP  /  CAPACITY & THERMAL CHECK"
        } else if elapsed < 3.35 {
            "SYSTEM STARTUP  /  ACTIVITY STREAMS ONLINE"
        } else {
            "SYSTEM STARTUP  /  TELEMETRY SYNCHRONIZING"
        }
    }

    fn instrument_value(&self, actual: f64, key: usize) -> f64 {
        let t = (self.base.time - self.startup_delay - Self::startup_offset(key)).max(0.0);
        let ease = |x: f64| x * x * (3.0 - 2.0 * x);
        if t < 0.9 {
            100.0 * ease(t / 0.9)
        } else if t < 1.15 {
            100.0
        } else if t < 2.05 {
            100.0 * (1.0 - ease((t - 1.15) / 0.9))
        } else if t < 2.35 {
            0.0
        } else if t < 3.15 {
            actual * ease((t - 2.35) / 0.8)
        } else {
            actual
        }
    }

    fn fmt_bytes(val: Option<u64>) -> String {
        let Some(v) = val else {
            return "Unavailable".into();
        };
        let mut fv = v as f64;
        for unit in ["B", "KiB", "MiB", "GiB", "TiB", "PiB"] {
            if fv < 1024.0 || unit == "PiB" {
                return format!("{fv:.2} {unit}");
            }
            fv /= 1024.0;
        }
        "Unavailable".into()
    }

    fn fmt_rate(val: f64) -> String {
        let mut fv = val.max(0.0);
        for unit in ["B/s", "KB/s", "MB/s", "GB/s"] {
            if fv < 1024.0 || unit == "GB/s" {
                return format!("{fv:.1} {unit}");
            }
            fv /= 1024.0;
        }
        "0.0 B/s".into()
    }

    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        cr: &Context,
        text: &str,
        x: f64,
        y: f64,
        size: f64,
        role: Role,
        align: &str,
        width: Option<f64>,
        backdrop: bool,
    ) -> (f64, f64) {
        let alpha = self.fade_in * self.base.luminance_factor;
        let color = match role {
            Role::Body => self.base.theme.text_primary_color(alpha),
            Role::Muted => self.base.theme.text_muted_color(alpha),
            Role::Accent => self.base.theme.text_accent_color(alpha),
            Role::Secondary => self.base.theme.text_secondary_accent_color(alpha),
            Role::Default => self.base.theme.text_secondary_color(alpha),
        };
        let weight = if matches!(role, Role::Accent) {
            Weight::Bold
        } else {
            Weight::Normal
        };
        self.base.draw_text(
            cr, text, x, y, FONT_MONO, size, color, align, weight, false, width, true, backdrop,
            0.74,
        )
    }

    fn card(&self, cr: &Context, x: f64, y: f64, w: f64, h: f64) {
        self.base
            .draw_glass_box(cr, x, y, w, h, 16.0, 0.76 * self.fade_in, 0.28);
    }

    fn section(&mut self, cr: &Context, number: &str, title: &str, y: f64, hint: &str) {
        let (nw, nh) = self
            .base
            .measure_text(cr, number, FONT_MONO, 11.5, Weight::Bold, None);
        let (tw, th) = self
            .base
            .measure_text(cr, title, FONT_MONO, 11.5, Weight::Normal, None);
        let (pad_x, pad_y, gap) = (12.0, 4.5, 12.0);
        let pill_x = 56.0;
        let num_x = pill_x + pad_x;
        let title_x = num_x + nw + gap;
        let pill_w = pad_x * 2.0 + nw + gap + tw;
        let pill_h = (nh.max(th) + pad_y * 2.0).max(24.0);
        self.base.draw_glass_box(
            cr,
            pill_x,
            y - pill_h * 0.5,
            pill_w,
            pill_h,
            9.0,
            0.74 * self.fade_in,
            0.22,
        );
        self.text(cr, number, num_x, y, 11.5, Role::Accent, "left", None, false);
        self.text(cr, title, title_x, y, 11.5, Role::Muted, "left", None, false);
        if !hint.is_empty() {
            let hint_max_w = (1536.0 - (pill_x + pill_w + 36.0)).max(140.0);
            self.text(
                cr,
                hint,
                1536.0,
                y,
                10.0,
                Role::Muted,
                "right",
                Some(hint_max_w),
                true,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn ring(
        &self,
        cr: &Context,
        cx: f64,
        cy: f64,
        radius: f64,
        value: f64,
        color: Rgba,
        peak: Option<f64>,
        lively: bool,
    ) {
        let start = PI * 0.75;
        let span = PI * 1.5;
        let end = start + span * value.clamp(0.0, 100.0) / 100.0;
        let fade = self.fade_in * self.base.luminance_factor;
        let ring_c = self.base.theme.graphic_color(color, 1.0, 3.0);

        cr.set_line_cap(LineCap::Round);
        cr.new_path();
        cr.arc(cx, cy, radius, start, start + span);
        let tc = self.base.theme.track_arc_color(fade);
        cr.set_source_rgba(tc[0], tc[1], tc[2], tc[3]);
        cr.set_line_width(5.0);
        let _ = cr.stroke();

        for tick in 0..21 {
            let angle = start + span * tick as f64 / 20.0;
            let inner = radius - if tick % 5 == 0 { 9.0 } else { 5.0 };
            cr.move_to(cx + angle.cos() * inner, cy + angle.sin() * inner);
            cr.line_to(cx + angle.cos() * (radius - 2.0), cy + angle.sin() * (radius - 2.0));
        }
        let tkc = self.base.theme.track_tick_inactive_color(fade);
        cr.set_source_rgba(tkc[0], tkc[1], tkc[2], tkc[3]);
        cr.set_line_width(1.0);
        let _ = cr.stroke();

        if value > 0.1 {
            cr.new_path();
            cr.arc(cx, cy, radius, start, end);
            let gc = with_alpha(ring_c, 0.14 * fade);
            cr.set_source_rgba(gc[0], gc[1], gc[2], gc[3]);
            cr.set_line_width(12.0);
            let _ = cr.stroke();

            cr.new_path();
            cr.arc(cx, cy, radius, start, end);
            let mc = with_alpha(ring_c, 0.90 * fade);
            cr.set_source_rgba(mc[0], mc[1], mc[2], mc[3]);
            cr.set_line_width(4.3);
            let _ = cr.stroke();

            cr.move_to(cx + end.cos() * (radius - 13.0), cy + end.sin() * (radius - 13.0));
            cr.line_to(cx + end.cos() * (radius + 5.0), cy + end.sin() * (radius + 5.0));
            let nc = self.base.theme.text_primary_color(fade);
            cr.set_source_rgba(nc[0], nc[1], nc[2], nc[3]);
            cr.set_line_width(2.0);
            let _ = cr.stroke();
        }
        if let Some(pk) = peak {
            let angle = start + span * pk.min(100.0) / 100.0;
            cr.move_to(cx + angle.cos() * (radius + 10.0), cy + angle.sin() * (radius + 10.0));
            cr.line_to(cx + angle.cos() * (radius + 17.0), cy + angle.sin() * (radius + 17.0));
            let pc = with_alpha(ring_c, 0.55 * fade);
            cr.set_source_rgba(pc[0], pc[1], pc[2], pc[3]);
            cr.set_line_width(2.0);
            let _ = cr.stroke();
        }
        if lively {
            let angle = self.base.time * 0.22 + self.base.monitor_index as f64;
            cr.new_path();
            cr.arc(cx, cy, radius * 0.78, angle, angle + 0.3);
            let lc = with_alpha(ring_c, 0.20 * fade);
            cr.set_source_rgba(lc[0], lc[1], lc[2], lc[3]);
            cr.set_line_width(1.0);
            let _ = cr.stroke();
        }
    }

    fn bar(&self, cr: &Context, x: f64, y: f64, w: f64, value: f64, color: Rgba) {
        let bc = self.base.theme.graphic_color(color, 1.0, 3.0);
        cr.set_line_width(4.0);
        cr.set_line_cap(LineCap::Round);
        cr.move_to(x, y);
        cr.line_to(x + w, y);
        let tc = self.base.theme.track_arc_color(self.fade_in);
        cr.set_source_rgba(tc[0], tc[1], tc[2], tc[3]);
        let _ = cr.stroke();
        let amount = (value / 100.0).clamp(0.0, 1.0);
        if amount > 0.0 {
            cr.move_to(x, y);
            cr.line_to(x + w * amount, y);
            let ac = with_alpha(bc, 0.78 * self.fade_in);
            cr.set_source_rgba(ac[0], ac[1], ac[2], ac[3]);
            let _ = cr.stroke();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn plot(&self, cr: &Context, x: f64, y: f64, w: f64, h: f64, series: &[(&[f64], Rgba)], maximum: f64) {
        let _ = cr.save();
        cr.rectangle(x - 2.0, y - 6.0, w + 4.0, h + 12.0);
        cr.clip();
        for frac in [0.0, 0.5, 1.0] {
            cr.move_to(x, y + frac * h);
            cr.line_to(x + w, y + frac * h);
        }
        let tc = self.base.theme.track_arc_color(self.fade_in);
        cr.set_source_rgba(tc[0], tc[1], tc[2], tc[3]);
        cr.set_line_width(0.8);
        let _ = cr.stroke();

        for (index, &(slice, color)) in series.iter().enumerate() {
            let sc = self.base.theme.graphic_color(color, 1.0, 3.0);
            let mut data: Vec<f64> = if slice.len() > 120 {
                slice[slice.len() - 120..].to_vec()
            } else if slice.is_empty() {
                vec![0.0, 0.0]
            } else {
                slice.to_vec()
            };
            if data.len() == 1 {
                data.push(data[0]);
            }
            let denom = (data.len() - 1) as f64;
            let max_v = maximum.max(1.0);
            let points: Vec<(f64, f64)> = data
                .iter()
                .enumerate()
                .map(|(i, &v)| (x + i as f64 * w / denom, y + h * (1.0 - (v / max_v).clamp(0.0, 1.0))))
                .collect();
            smooth_path(cr, &points, false);
            let ac = with_alpha(sc, 0.82 * self.fade_in);
            cr.set_source_rgba(ac[0], ac[1], ac[2], ac[3]);
            cr.set_line_width(if index == 0 { 1.8 } else { 1.3 });
            if index == 0 {
                cr.set_dash(&[], 0.0);
            } else {
                cr.set_dash(&[5.0, 4.0], 0.0);
            }
            let _ = cr.stroke();
            cr.set_dash(&[], 0.0);

            if let Some(&(px, py)) = points.last() {
                cr.new_path();
                cr.arc(px, py, 3.5 + (self.base.time * 1.5).sin() * 0.5, 0.0, TAU);
                let dc = with_alpha(sc, 0.55 * self.fade_in);
                cr.set_source_rgba(dc[0], dc[1], dc[2], dc[3]);
                let _ = cr.fill();
            }
        }

        let scan = x + ((self.base.time * 0.045) % 1.0) * w;
        cr.move_to(scan, y);
        cr.line_to(scan, y + h);
        let sc2 = self.base.theme.track_arc_color(self.fade_in * 0.8);
        cr.set_source_rgba(sc2[0], sc2[1], sc2[2], sc2[3]);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
        let _ = cr.restore();
    }

    fn component_alpha(&self, delay: f64) -> (f64, f64) {
        let elapsed = (self.base.time - self.startup_delay - delay).max(0.0);
        let mut amount = (elapsed / 0.45).min(1.0);
        amount = amount * amount * (3.0 - 2.0 * amount);
        ((1.0 - amount) * 8.0, 0.20 + 0.80 * amount)
    }

    fn detail_card(&mut self, cr: &Context, x: f64, title: &str, rows: &[(&str, String)]) {
        let (card_w, card_h, pad_x) = (464.0, 218.0, 18.0);
        self.card(cr, x, 746.0, card_w, card_h);
        self.text(cr, title, x + pad_x, 768.0, 11.5, Role::Accent, "left", Some(card_w - pad_x * 2.0), false);
        if rows.is_empty() {
            return;
        }
        let mut max_label_w = 0.0_f64;
        for (label, _) in rows {
            let (lw, _) = self.base.measure_text(cr, label, FONT_MONO, 10.0, Weight::Normal, None);
            max_label_w = max_label_w.max(lw);
        }
        let label_w = (max_label_w + 4.0).clamp(78.0, 144.0);
        let val_x = x + pad_x + label_w + 14.0;
        let val_w = ((x + card_w - pad_x) - val_x).max(140.0);
        let row_step = if rows.len() > 10 {
            ((746.0 + card_h - 14.0 - 792.0) / (rows.len() - 1).max(1) as f64).min(17.0)
        } else {
            17.0
        };
        for (i, (label, value)) in rows.iter().enumerate() {
            let ry = 792.0 + i as f64 * row_step;
            self.text(cr, label, x + pad_x, ry, 10.0, Role::Muted, "left", Some(label_w), false);
            self.text(cr, value, val_x, ry, 10.0, Role::Default, "left", Some(val_w), false);
        }
    }
}

impl ScreensaverMode for SystemDashboardMode {
    fn target_fps(&self) -> u32 {
        30
    }

    fn update(&mut self, dt: f64, metrics: Option<&SystemMetrics>, _media: Option<&MediaInfo>) {
        self.base.update_base(dt);
        self.fade_in = (self.fade_in + dt.max(0.0) * 1.2).min(1.0);
        let Some(m) = metrics else {
            return;
        };

        let targets = [
            m.cpu_percent,
            m.gpu_percent,
            m.mem_percent,
            m.cpu_temp_c,
            m.disk_percent,
            m.load_1m_percent,
            m.battery_percent as f64,
        ];
        let blend = 1.0 - (-dt.max(0.0) * 5.0).exp();
        for i in 0..7 {
            let v = if targets[i].is_finite() {
                targets[i].max(0.0)
            } else {
                0.0
            };
            self.values[i] += (v - self.values[i]) * blend;
        }
        for i in 0..3 {
            let val = self.values[i].min(100.0);
            if val >= self.peaks[i][0] {
                self.peaks[i] = [val, 3.0];
            } else {
                self.peaks[i][1] = (self.peaks[i][1] - dt).max(0.0);
                if self.peaks[i][1] == 0.0 {
                    self.peaks[i][0] = val.max(self.peaks[i][0] - dt.max(0.0) * 8.0);
                }
            }
        }
        if self.cores.len() != m.cpu_per_core.len() {
            self.cores = m.cpu_per_core.clone();
        } else {
            for (c, &v) in self.cores.iter_mut().zip(&m.cpu_per_core) {
                *c += (v - *c) * blend;
            }
        }

        self.metrics = Some(CockpitMetrics {
            cpu_percent: m.cpu_percent,
            gpu_percent: m.gpu_percent,
            mem_percent: m.mem_percent,
            cpu_temp_c: m.cpu_temp_c,
            cpu_temp_valid: m.cpu_temp_valid,
            disk_percent: m.disk_percent,
            load_1m_percent: m.load_1m_percent,
            battery_percent: m.battery_percent,
            has_battery: m.has_battery,
            battery_status: m.battery_status.clone(),
            ac_online: m.ac_online,
            cpu_per_core: m.cpu_per_core.clone(),
            cpu_cores: m.cpu_cores,
            cpu_freq_avg_ghz: m.cpu_freq_avg_ghz,
            cpu_model: m.cpu_model.clone(),
            cpu_governor: m.cpu_governor.clone(),
            has_gpu: m.has_gpu,
            gpu_clock_mhz: m.gpu_clock_mhz,
            gpu_temp_c: m.gpu_temp_c,
            gpu_vram_used_mib: m.gpu_vram_used_mib,
            gpu_vram_total_mib: m.gpu_vram_total_mib,
            gpu_vram_percent: m.gpu_vram_percent,
            mem_used_gib: m.mem_used_gib,
            mem_total_gib: m.mem_total_gib,
            mem_avail_gib: m.mem_avail_gib,
            swap_used_gib: m.swap_used_gib,
            swap_total_gib: m.swap_total_gib,
            swap_percent: m.swap_percent,
            disk_free_gib: m.disk_free_gib,
            disk_used_gib: m.disk_used_gib,
            disk_total_gib: m.disk_total_gib,
            nvme_temp_c: m.nvme_temp_c,
            nvme_temp_valid: m.nvme_temp_valid,
            disk_today_read_bytes: m.disk_today_read_bytes,
            disk_today_write_bytes: m.disk_today_write_bytes,
            disk_today_partial: m.disk_today_partial,
            disk_read_mb_s: m.disk_read_mb_s,
            disk_read_iops: m.disk_read_iops,
            disk_write_mb_s: m.disk_write_mb_s,
            disk_write_iops: m.disk_write_iops,
            ssd_smart: m.ssd_smart.clone(),
            power_sensor_valid: m.power_sensor_valid,
            cpu_power_w: m.cpu_power_w,
            cpu_volt_v: m.cpu_volt_v,
            cpu_current_a: m.cpu_current_a,
            gpu_power_w: m.gpu_power_w,
            gpu_volt_v: m.gpu_volt_v,
            gpu_current_a: m.gpu_current_a,
            soc_power_w: m.soc_power_w,
            soc_volt_v: m.soc_volt_v,
            soc_current_a: m.soc_current_a,
            ram_power_w: m.ram_power_w,
            ram_volt_v: m.ram_volt_v,
            ram_current_a: m.ram_current_a,
            ram_speed_gbs: m.ram_speed_gbs,
            bat_volt_v: m.bat_volt_v,
            bat_current_a: m.bat_current_a,
            bat_power_w: m.bat_power_w,
            net_rx_rate: m.net_rx_rate,
            net_tx_rate: m.net_tx_rate,
            primary_net_iface: m.primary_net_iface.clone(),
            cpu_history: m.cpu_history.iter().copied().collect(),
            gpu_history: m.gpu_history.iter().copied().collect(),
            net_rx_history: m.net_rx_history.iter().copied().collect(),
            net_tx_history: m.net_tx_history.iter().copied().collect(),
            pressure_cpu: m.pressure_cpu,
            pressure_memory: m.pressure_memory,
            pressure_io: m.pressure_io,
            kernel: m.kernel.clone(),
            load_avg: m.load_avg.clone(),
            procs_str: m.procs_str.clone(),
            uptime_str: m.uptime_str.clone(),
            user: m.user.clone(),
            hostname: m.hostname.clone(),
        });
    }

    fn update_theme(&mut self, theme: &ThemePalette) {
        self.base.update_theme(theme);
    }

    fn update_config(&mut self, config: &Config) {
        self.base.update_config(config);
    }

    fn render(&mut self, cr: &Context, width: i32, height: i32, _scale: f64) {
        self.base.clear_background(cr, width, height);
        let (w, h) = (width as f64, height as f64);
        let s = (w / 1600.0).min(h / 1000.0);
        if s <= 0.0 {
            return;
        }
        let _ = cr.save();
        cr.translate(
            (w - 1600.0 * s) * 0.5 + (self.base.burn_x + self.base.jitter_x) * 0.12 * s,
            (h - 1000.0 * s) * 0.5 + (self.base.burn_y + self.base.jitter_y) * 0.12 * s,
        );
        cr.scale(s, s);

        let now = Local::now();
        let sec = now.timestamp();
        if sec != self.cached_sec {
            self.cached_sec = sec;
            self.clock_str = if self.base.config.clock_format_24h {
                now.format("%H:%M:%S").to_string()
            } else {
                now.format("%I:%M:%S %p").to_string()
            };
            self.date_str = now.format("%A · %d %B %Y").to_string().to_uppercase();
        }

        self.card(cr, 64.0, 24.0, 1472.0, 86.0);
        let clock_s = self.clock_str.clone();
        let date_s = self.date_str.clone();
        let (clock_w, _) = self.base.measure_text(cr, &clock_s, FONT_MONO, 26.0, Weight::Normal, None);
        let (date_w, _) = self.base.measure_text(cr, &date_s, FONT_MONO, 10.0, Weight::Normal, None);
        let header_left_w = (1516.0 - clock_w.max(date_w) - 84.0 - 28.0).max(240.0);
        self.text(cr, "SYSTEM COCKPIT", 84.0, 53.0, 24.0, Role::Accent, "left", Some(header_left_w), false);
        let cap = self.startup_caption();
        self.text(cr, cap, 84.0, 90.0, 10.0, Role::Muted, "left", Some(header_left_w), false);
        self.text(cr, &clock_s, 1516.0, 49.0, 26.0, Role::Body, "right", Some(560.0), false);
        self.text(cr, &date_s, 1516.0, 87.0, 10.0, Role::Muted, "right", Some(560.0), false);

        let Some(m) = self.metrics.clone() else {
            self.text(cr, "Waiting for the first system sample…", 800.0, 480.0, 14.0, Role::Muted, "center", None, false);
            let _ = cr.restore();
            return;
        };

        let accent = self.base.theme.graphic_accent_color(1.0);
        let secondary = self.base.theme.graphic_secondary_color(1.0);
        let startup_complete = self.startup_complete();

        self.section(cr, "01", "CORE LOAD", 137.0, "NEEDLE = CURRENT  ·  OUTER MARK = RECENT PEAK");
        let core_cards = [
            (
                0usize,
                "CPU",
                if m.cpu_temp_valid {
                    format!("{:.2} GHz · {:.0}°C", m.cpu_freq_avg_ghz, m.cpu_temp_c)
                } else {
                    format!("{:.2} GHz", m.cpu_freq_avg_ghz)
                },
            ),
            (
                1usize,
                "GPU",
                if m.has_gpu {
                    format!("{:.0} MHz · {:.0}°C", m.gpu_clock_mhz, m.gpu_temp_c)
                } else {
                    "No supported GPU sensor".into()
                },
            ),
            (
                2usize,
                "MEMORY",
                format!("{:.1} / {:.1} GB", m.mem_used_gib, m.mem_total_gib),
            ),
        ];

        for (i, (key, label, sub)) in core_cards.iter().enumerate() {
            let x = 64.0 + i as f64 * 504.0;
            let (dy, grp_a) = self.component_alpha(Self::startup_offset(*key));
            let _ = cr.save();
            cr.translate(0.0, dy);
            let grouped = grp_a < 0.999;
            if grouped {
                cr.push_group();
            }
            self.card(cr, x, 158.0, 464.0, 245.0);
            if !startup_complete {
                self.text(cr, self.instrument_phase(*key), x + 442.0, 179.0, 8.0, Role::Muted, "right", Some(100.0), false);
            }
            let color = if *key == 1 { secondary } else { accent };
            let value = self.instrument_value(self.values[*key], *key);
            let available = *key != 1 || m.has_gpu;
            let ring_val = if available || self.instrument_phase(*key) != "LIVE" {
                value
            } else {
                0.0
            };
            let pk_val = self.instrument_value(self.peaks[*key][0], *key);
            self.ring(cr, x + 232.0, 252.0, 74.0, ring_val, color, Some(pk_val), true);
            self.text(cr, label, x + 232.0, 222.0, 12.0, Role::Muted, "center", Some(92.0), false);
            let val_str = if !available {
                "N/A".into()
            } else if self.instrument_phase(*key) == "WAITING" {
                "—".into()
            } else {
                format!("{value:.1}%")
            };
            let val_pt = self.base.fit_font_size(cr, &val_str, FONT_MONO, 28.0, 18.0, 96.0, Weight::Normal);
            self.text(cr, &val_str, x + 232.0, 257.0, val_pt, Role::Body, "center", Some(104.0), false);
            self.text(cr, sub, x + 232.0, 325.0, 11.0, Role::Secondary, "center", Some(416.0), false);

            match *key {
                0 => {
                    self.text(cr, &format!("CORE ACTIVITY  ·  {} THREADS", m.cpu_cores), x + 22.0, 353.0, 10.0, Role::Muted, "left", Some(420.0), false);
                    let stride = (self.cores.len().div_ceil(32)).max(1);
                    let bars: Vec<f64> = self.cores.chunks(stride).map(|ch| ch.iter().sum::<f64>() / ch.len() as f64).collect();
                    let count = bars.len();
                    if count > 0 {
                        let (gap, total) = (3.0, 420.0);
                        let bar_w = ((total - gap * (count - 1) as f64) / count as f64).max(0.5);
                        for (c, &load) in bars.iter().enumerate() {
                            let bx = x + 22.0 + c as f64 * (bar_w + gap);
                            let bh = (self.instrument_value(load, 0).min(100.0) * 0.22).max(2.0);
                            cr.rectangle(bx, 383.0 - bh, bar_w, bh);
                            let bc = with_alpha(accent, (0.28 + load.min(100.0) * 0.006) * self.fade_in);
                            cr.set_source_rgba(bc[0], bc[1], bc[2], bc[3]);
                            let _ = cr.fill();
                        }
                    }
                }
                1 => {
                    self.text(cr, &format!("VRAM  {:.0} / {:.0} MB", m.gpu_vram_used_mib, m.gpu_vram_total_mib), x + 22.0, 353.0, 10.0, Role::Muted, "left", Some(420.0), false);
                    let vram_v = self.instrument_value(m.gpu_vram_percent, 1);
                    self.bar(cr, x + 22.0, 380.0, 420.0, vram_v, secondary);
                }
                _ => {
                    self.text(cr, &format!("FREE {:.1} GB  ·  SWAP {:.1} / {:.1} GB", m.mem_avail_gib, m.swap_used_gib, m.swap_total_gib), x + 22.0, 353.0, 10.0, Role::Muted, "left", Some(420.0), false);
                    let swap_v = self.instrument_value(m.swap_percent, 2);
                    self.bar(cr, x + 22.0, 380.0, 420.0, swap_v, accent);
                }
            }

            if grouped {
                let _ = cr.pop_group_to_source();
                let _ = cr.paint_with_alpha(grp_a);
            }
            let _ = cr.restore();
        }

        self.section(cr, "02", "CAPACITY & THERMALS", 430.0, "");
        let temp_ok = m.cpu_temp_valid;
        let support = [
            (
                3usize,
                "CPU TEMPERATURE",
                if temp_ok { format!("{:.0}°C", self.instrument_value(self.values[3], 3)) } else { "N/A".into() },
                if temp_ok { "0–100°C display scale".into() } else { "Sensor unavailable".into() },
                if temp_ok { self.values[3] } else { 0.0 },
            ),
            (
                4usize,
                "ROOT STORAGE",
                format!("{:.0}%", self.instrument_value(self.values[4], 4)),
                format!("{:.1} GB available", m.disk_free_gib),
                self.values[4],
            ),
            (
                5usize,
                "LOAD / CAPACITY",
                format!("{:.0}%", self.instrument_value(self.values[5], 5)),
                format!("1m load / {} threads", m.cpu_cores),
                self.values[5],
            ),
            (
                6usize,
                if m.has_battery { "BATTERY" } else { "POWER SOURCE" },
                if m.has_battery { format!("{:.0}%", self.instrument_value(self.values[6], 6)) } else { "AC".into() },
                if m.has_battery { m.battery_status.clone() } else { "No battery installed".into() },
                if m.has_battery { self.values[6] } else { 0.0 },
            ),
        ];

        for (i, (key, label, val_raw, detail, pct)) in support.iter().enumerate() {
            let value = if self.instrument_phase(*key) == "WAITING" { "—" } else { val_raw.as_str() };
            let x = 64.0 + i as f64 * 378.0;
            let (dy, grp_a) = self.component_alpha(Self::startup_offset(*key));
            let _ = cr.save();
            cr.translate(0.0, dy);
            let grouped = grp_a < 0.999;
            if grouped {
                cr.push_group();
            }
            self.card(cr, x, 451.0, 338.0, 108.0);
            let ring_v = self.instrument_value(*pct, *key);
            self.ring(cr, x + 61.0, 505.0, 30.0, ring_v, accent, None, false);
            let avail_w = 211.0;
            let mut label_w = avail_w;
            if !startup_complete {
                let phase_str = self.instrument_phase(*key);
                let (phase_w, _) = self.base.measure_text(cr, phase_str, FONT_MONO, 7.0, Weight::Normal, None);
                label_w = (avail_w - phase_w - 12.0).max(80.0);
                self.text(cr, phase_str, x + 320.0, 459.0, 7.0, Role::Muted, "right", Some(80.0), false);
            }
            self.text(cr, label, x + 113.0, 474.0, 10.0, Role::Muted, "left", Some(label_w), false);
            let val_pt = self.base.fit_font_size(cr, value, FONT_MONO, 24.0, 14.0, avail_w, Weight::Normal);
            self.text(cr, value, x + 113.0, 504.0, val_pt, Role::Body, "left", Some(avail_w), false);
            self.text(cr, detail, x + 113.0, 541.0, 9.5, Role::Muted, "left", Some(avail_w), false);
            if grouped {
                let _ = cr.pop_group_to_source();
                let _ = cr.paint_with_alpha(grp_a);
            }
            let _ = cr.restore();
        }

        // Section 03 Activity
        {
            let (dy, grp_a) = self.component_alpha(2.55);
            let _ = cr.save();
            cr.translate(0.0, dy);
            let grouped = grp_a < 0.999;
            if grouped {
                cr.push_group();
            }
            self.section(cr, "03", "ACTIVITY", 588.0, "SOLID = CPU / RECEIVE  ·  DASHED = GPU / SEND");
            let cpu_stats = format!("CPU {:.0}%   GPU {:.0}%", self.values[0], self.values[1]);
            let net_stats = format!("↓ {}   ↑ {}", Self::fmt_rate(m.net_rx_rate), Self::fmt_rate(m.net_tx_rate));
            let (cpu_sw, _) = self.base.measure_text(cr, &cpu_stats, FONT_MONO, 10.0, Weight::Normal, None);
            let (net_sw, _) = self.base.measure_text(cr, &net_stats, FONT_MONO, 10.0, Weight::Normal, None);

            for (cx_card, title, stat_w) in [(64.0, "PROCESSOR HISTORY", cpu_sw), (820.0, "NETWORK THROUGHPUT", net_sw)] {
                self.card(cr, cx_card, 609.0, 716.0, 110.0);
                let tw = ((716.0 - 38.0) - stat_w.min(360.0) - 16.0).max(140.0);
                self.text(cr, title, cx_card + 18.0, 630.0, 10.0, Role::Accent, "left", Some(tw), false);
            }
            self.text(cr, &cpu_stats, 760.0, 630.0, 10.0, Role::Muted, "right", Some(360.0), false);
            self.plot(cr, 84.0, 652.0, 676.0, 47.0, &[(&m.cpu_history, accent), (&m.gpu_history, secondary)], 100.0);
            self.text(cr, &net_stats, 1516.0, 630.0, 10.0, Role::Muted, "right", Some(360.0), false);
            let mut net_max = 1024.0_f64;
            for &v in m.net_rx_history.iter().chain(m.net_tx_history.iter()) {
                net_max = net_max.max(v);
            }
            net_max *= 1.15;
            self.plot(cr, 840.0, 652.0, 676.0, 47.0, &[(&m.net_rx_history, accent), (&m.net_tx_history, secondary)], net_max);
            self.text(cr, "LAST MINUTE", 84.0, 708.0, 8.5, Role::Muted, "left", Some(260.0), false);
            self.text(cr, &format!("AUTO SCALE  {}", Self::fmt_rate(net_max)), 1516.0, 708.0, 8.5, Role::Muted, "right", Some(360.0), false);

            if grouped {
                let _ = cr.pop_group_to_source();
                let _ = cr.paint_with_alpha(grp_a);
            }
            let _ = cr.restore();
        }

        // Section 04 Detail cards
        {
            let (dy, grp_a) = self.component_alpha(3.35);
            let _ = cr.save();
            cr.translate(0.0, dy);
            let grouped = grp_a < 0.999;
            if grouped {
                cr.push_group();
            }
            let power_rows = vec![
                ("CPU est.", format!("{:.1} W  · {:.2} V · {:.1} A", m.cpu_power_w, m.cpu_volt_v, m.cpu_current_a)),
                ("GPU est.", format!("{:.1} W  · {:.2} V · {:.1} A", m.gpu_power_w, m.gpu_volt_v, m.gpu_current_a)),
                (
                    if m.power_sensor_valid { "POWER SENSOR" } else { "TOTAL est." },
                    if m.power_sensor_valid {
                        format!("{:.1} W (sensor)", m.soc_power_w)
                    } else {
                        format!("{:.1} W · {:.2} V · {:.1} A", m.soc_power_w, m.soc_volt_v, m.soc_current_a)
                    },
                ),
                ("DRAM est.", format!("{:.1} W  · {:.2} V · {:.1} A", m.ram_power_w, m.ram_volt_v, m.ram_current_a)),
                (
                    "BATTERY",
                    if m.has_battery {
                        format!("{:.1} V · {:.2} A · {:.1} W", m.bat_volt_v, m.bat_current_a, m.bat_power_w)
                    } else {
                        "Not installed".into()
                    },
                ),
                ("AC INPUT", if m.ac_online { "Connected" } else { "Disconnected" }.into()),
            ];
            self.detail_card(cr, 64.0, "POWER & ELECTRICAL", &power_rows);

            let today_flag = if m.disk_today_partial { " *" } else { "" };
            let smart = &m.ssd_smart;
            let io_count = if let (Some(rc), Some(wc)) = (smart.read_commands, smart.write_commands) {
                let sfx = if smart.updated_at.is_some() { " · snapshot" } else { "" };
                format!("{} (R+W){sfx}", rc + wc)
            } else {
                "Not exposed · refresh SMART".into()
            };
            let health_text = if let Some(hp) = smart.health_percent {
                format!("{hp}% endurance · wear {}%", smart.wear_used_percent.unwrap_or(0))
            } else {
                "SMART unavailable".into()
            };
            let storage_rows = vec![
                (
                    "ROOT / TEMP",
                    if m.nvme_temp_valid {
                        format!("{:.0}/{:.0} GB · {:.0}°C", m.disk_used_gib, m.disk_total_gib, m.nvme_temp_c)
                    } else {
                        format!("{:.0}/{:.0} GB", m.disk_used_gib, m.disk_total_gib)
                    },
                ),
                ("TODAY READ", format!("{}{today_flag}", Self::fmt_bytes(m.disk_today_read_bytes))),
                ("TODAY WRITE", format!("{}{today_flag}", Self::fmt_bytes(m.disk_today_write_bytes))),
                ("READ NOW", format!("{:.1} MB/s · {:.0} IOPS", m.disk_read_mb_s, m.disk_read_iops)),
                ("WRITE NOW", format!("{:.1} MB/s · {:.0} IOPS", m.disk_write_mb_s, m.disk_write_iops)),
                ("SSD LIFE R", Self::fmt_bytes(smart.read_bytes)),
                ("SSD LIFE W", Self::fmt_bytes(smart.write_bytes)),
                ("SSD LIFE IOs", io_count),
                ("SSD HEALTH", health_text),
                ("MEM / VM", format!("{:.1}G free · {:.2}G/s pages", m.mem_avail_gib, m.ram_speed_gbs)),
            ];
            self.detail_card(cr, 568.0, "STORAGE & MEMORY I/O", &storage_rows);

            let p_str = |p: Option<f64>| p.map(|v| format!("{v:.1}%")).unwrap_or_else(|| "—".into());
            let runtime_rows = vec![
                ("KERNEL", m.kernel.clone()),
                ("LOAD 1/5/15m", m.load_avg.clone()),
                ("TASKS", m.procs_str.clone()),
                ("PRESSURE 10s", format!("CPU {} · MEM {} · IO {}", p_str(m.pressure_cpu), p_str(m.pressure_memory), p_str(m.pressure_io))),
                ("GOVERNOR", m.cpu_governor.clone()),
                ("UPTIME", m.uptime_str.clone()),
            ];
            self.detail_card(cr, 1072.0, "RUNTIME & RESOURCE PRESSURE", &runtime_rows);

            if grouped {
                let _ = cr.pop_group_to_source();
                let _ = cr.paint_with_alpha(grp_a);
            }
            let _ = cr.restore();
        }

        let (cw, _) = self.text(cr, "DAILY * = TRACKED TODAY", 800.0, 981.0, 9.0, Role::Muted, "center", Some(360.0), true);
        let pill_pad = (9.0_f64 * 0.65).max(8.0);
        let center_half = cw * 0.5 + pill_pad;
        let left_w = ((800.0 - center_half) - 64.0 - 20.0).max(120.0);
        let right_w = (1536.0 - (800.0 + center_half) - 20.0).max(120.0);
        let clean_cpu = m.cpu_model.replace(" with Radeon Graphics", "");
        self.text(cr, &clean_cpu, 64.0, 981.0, 9.5, Role::Muted, "left", Some(left_w), true);
        self.text(cr, &format!("{}@{}  ·  {}", m.user, m.hostname, m.primary_net_iface), 1536.0, 981.0, 9.5, Role::Muted, "right", Some(right_w), true);

        let _ = cr.restore();
    }
}
