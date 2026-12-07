use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::{BaseModeState, FONT_MONO, FONT_SANS};
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::{with_alpha, ThemePalette};
use cairo::{Context, LinearGradient};
use chrono::Local;
use pango::{Alignment, Weight};
use std::f64::consts::PI;

pub struct ClockMode {
    base: BaseModeState,
    fade_in: f64,
    orbit_angle: f64,
    metrics: Option<SystemMetricsSnapshot>,
}

#[derive(Clone, Default)]
struct SystemMetricsSnapshot {
    cpu_percent: f64,
    gpu_percent: f64,
    soc_power_w: f64,
    mem_used_gib: f64,
    battery_percent: i64,
    uptime_str: String,
}

impl ClockMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        Self {
            base: BaseModeState::new(theme, config, monitor_index),
            fade_in: 0.0,
            orbit_angle: 0.0,
            metrics: None,
        }
    }
}

impl ScreensaverMode for ClockMode {
    fn target_fps(&self) -> u32 {
        30
    }

    fn update(&mut self, dt: f64, metrics: Option<&SystemMetrics>, _media: Option<&MediaInfo>) {
        self.base.update_base(dt);
        if let Some(m) = metrics {
            self.metrics = Some(SystemMetricsSnapshot {
                cpu_percent: m.cpu_percent,
                gpu_percent: m.gpu_percent,
                soc_power_w: m.soc_power_w,
                mem_used_gib: m.mem_used_gib,
                battery_percent: m.battery_percent,
                uptime_str: m.uptime_str.clone(),
            });
        }
        self.orbit_angle += dt * 0.08;
        if self.fade_in < 1.0 {
            self.fade_in = (self.fade_in + dt * 1.5).min(1.0);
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
        let (w, h) = (width as f64, height as f64);
        let cx = w * 0.5 + self.base.burn_x + self.base.jitter_x;
        let cy = h * 0.48 + self.base.burn_y + self.base.jitter_y;

        let now = Local::now();
        let alpha = self.fade_in * self.base.luminance_factor;

        let base_size = w.min(h);
        let clock_font_size = (base_size * 0.13).max(64.0);
        let date_font_size = (clock_font_size * 0.17).max(13.0);
        let sys_font_size = (clock_font_size * 0.13).max(11.0);

        // 1. Subtle Planetary Celestial Ring
        let halo_radius = clock_font_size * 1.8;
        let _ = cr.save();
        cr.translate(cx, cy - 10.0);
        cr.rotate(self.orbit_angle);
        let ring_pat = LinearGradient::new(-halo_radius, -halo_radius, halo_radius, halo_radius);
        let acc = with_alpha(self.base.theme.accent, 0.16 * alpha);
        let pri = with_alpha(self.base.theme.primary, 0.04 * alpha);
        let bkg = with_alpha(self.base.theme.background, 0.0);
        ring_pat.add_color_stop_rgba(0.0, acc[0], acc[1], acc[2], acc[3]);
        ring_pat.add_color_stop_rgba(0.5, pri[0], pri[1], pri[2], pri[3]);
        ring_pat.add_color_stop_rgba(1.0, bkg[0], bkg[1], bkg[2], bkg[3]);
        let _ = cr.set_source(&ring_pat);
        cr.set_line_width(1.8);
        cr.arc(0.0, 0.0, halo_radius, 0.0, 2.0 * PI);
        let _ = cr.stroke();

        let node_x = halo_radius * (self.orbit_angle * 1.5).cos();
        let node_y = halo_radius * (self.orbit_angle * 1.5).sin();
        cr.arc(node_x, node_y, 2.5, 0.0, 2.0 * PI);
        let nc = with_alpha(self.base.theme.accent, 0.45 * alpha);
        cr.set_source_rgba(nc[0], nc[1], nc[2], nc[3]);
        let _ = cr.fill();
        let _ = cr.restore();

        // 2. Time Strings
        let hours_str = if self.base.config.clock_format_24h {
            now.format("%H").to_string()
        } else {
            now.format("%I").to_string()
        };
        let mins_str = now.format("%M").to_string();
        let secs_str = now.format("%S").to_string();

        let colon_alpha = if self.base.config.clock_colon_blink {
            0.3 + 0.7 * ((self.base.time * 3.14159).sin() * 0.5 + 0.5)
        } else {
            1.0
        };

        let layout_h = self.base.create_pango_layout(
            cr,
            &hours_str,
            FONT_MONO,
            clock_font_size,
            Weight::Bold,
            Alignment::Center,
        );
        let layout_m = self.base.create_pango_layout(
            cr,
            &mins_str,
            FONT_MONO,
            clock_font_size,
            Weight::Bold,
            Alignment::Center,
        );
        let layout_c = self.base.create_pango_layout(
            cr,
            ":",
            FONT_MONO,
            clock_font_size,
            Weight::Light,
            Alignment::Center,
        );

        let (_, ext_h) = layout_h.pixel_extents();
        let (_, ext_m) = layout_m.pixel_extents();
        let (_, ext_c) = layout_c.pixel_extents();

        let (w_h, h_h) = (ext_h.width() as f64, ext_h.height() as f64);
        let w_m = ext_m.width() as f64;
        let w_c = ext_c.width() as f64;

        let spacing = clock_font_size * 0.14;
        let mut total_clock_w = w_h + w_c + w_m + spacing * 2.0;

        let layout_s = if self.base.config.clock_show_seconds {
            let l = self.base.create_pango_layout(
                cr,
                &format!(" {secs_str}"),
                FONT_MONO,
                clock_font_size * 0.42,
                Weight::Normal,
                Alignment::Center,
            );
            let (_, ext_s) = l.pixel_extents();
            total_clock_w += ext_s.width() as f64 + spacing;
            Some(l)
        } else {
            None
        };

        let start_x = cx - total_clock_w * 0.5;
        let clock_y = cy - h_h * 0.5 - 20.0;

        let primary_c = self.base.oled_color(self.base.theme.text_primary_color(alpha * 0.96), 1.0);
        let glow_c = with_alpha(self.base.theme.accent, alpha * 0.25);
        let bg_c = self.base.theme.background;
        let scrim_c = if self.base.theme.is_dark {
            [bg_c[0].min(0.05), bg_c[1].min(0.06), bg_c[2].min(0.08), alpha * 0.72]
        } else {
            [bg_c[0].max(0.93), bg_c[1].max(0.93), bg_c[2].max(0.96), alpha * 0.24]
        };

        cr.set_source_rgba(scrim_c[0], scrim_c[1], scrim_c[2], scrim_c[3]);
        cr.move_to(start_x, clock_y + 2.0);
        pangocairo::functions::show_layout(cr, &layout_h);
        cr.set_source_rgba(glow_c[0], glow_c[1], glow_c[2], glow_c[3]);
        for &(dx, dy) in &[(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
            cr.move_to(start_x + dx, clock_y + dy);
            pangocairo::functions::show_layout(cr, &layout_h);
        }
        cr.set_source_rgba(primary_c[0], primary_c[1], primary_c[2], primary_c[3]);
        cr.move_to(start_x, clock_y);
        pangocairo::functions::show_layout(cr, &layout_h);

        let colon_x = start_x + w_h + spacing;
        let colon_c = self.base.oled_color(
            with_alpha(self.base.theme.text_accent_color(1.0), alpha * colon_alpha),
            1.0,
        );
        cr.set_source_rgba(scrim_c[0], scrim_c[1], scrim_c[2], scrim_c[3] * colon_alpha);
        cr.move_to(colon_x, clock_y + 2.0);
        pangocairo::functions::show_layout(cr, &layout_c);
        cr.set_source_rgba(colon_c[0], colon_c[1], colon_c[2], colon_c[3]);
        cr.move_to(colon_x, clock_y);
        pangocairo::functions::show_layout(cr, &layout_c);

        let mins_x = colon_x + w_c + spacing;
        cr.set_source_rgba(scrim_c[0], scrim_c[1], scrim_c[2], scrim_c[3]);
        cr.move_to(mins_x, clock_y + 2.0);
        pangocairo::functions::show_layout(cr, &layout_m);
        cr.set_source_rgba(glow_c[0], glow_c[1], glow_c[2], glow_c[3]);
        for &(dx, dy) in &[(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
            cr.move_to(mins_x + dx, clock_y + dy);
            pangocairo::functions::show_layout(cr, &layout_m);
        }
        cr.set_source_rgba(primary_c[0], primary_c[1], primary_c[2], primary_c[3]);
        cr.move_to(mins_x, clock_y);
        pangocairo::functions::show_layout(cr, &layout_m);

        if let Some(ref ls) = layout_s {
            let secs_x = mins_x + w_m + spacing;
            let secs_y = clock_y + h_h * 0.48;
            let secs_c = self.base.oled_color(self.base.theme.text_secondary_color(alpha * 0.90), 1.0);
            cr.set_source_rgba(scrim_c[0], scrim_c[1], scrim_c[2], scrim_c[3]);
            cr.move_to(secs_x, secs_y + 1.5);
            pangocairo::functions::show_layout(cr, ls);
            cr.set_source_rgba(secs_c[0], secs_c[1], secs_c[2], secs_c[3]);
            cr.move_to(secs_x, secs_y);
            pangocairo::functions::show_layout(cr, ls);
        }

        // 3. Date
        let mut date_h = 0.0;
        let date_y1 = clock_y + h_h + 28.0;
        if self.base.config.clock_show_date {
            let weekday_str = now.format("%A").to_string().to_uppercase();
            let date_str = now.format("%d · %B · %Y").to_string().to_uppercase();
            let full = format!("{weekday_str}  —  {date_str}");
            let date_c = self.base.oled_color(self.base.theme.text_secondary_color(alpha * 0.96), 1.0);
            let (_, dh) = self.base.draw_text(
                cr,
                &full,
                cx,
                date_y1,
                FONT_SANS,
                date_font_size,
                date_c,
                "center",
                Weight::Medium,
                false,
                Some(w * 0.86),
                true,
                true,
                0.68,
            );
            date_h = dh;
        }

        // 4. Floating System Telemetry
        if self.base.config.clock_show_system_info
            && let Some(ref m) = self.metrics
        {
            let telem_text = format!(
                "CPU {:04.1}%   ·   GPU {:04.1}% ({:.0}W)   ·   RAM {:.1}G   ·   BAT {}%   ·   UP {}",
                m.cpu_percent, m.gpu_percent, m.soc_power_w, m.mem_used_gib, m.battery_percent, m.uptime_str
            );
            let (_, sys_h) = self.base.measure_text(
                cr,
                &telem_text,
                FONT_MONO,
                sys_font_size,
                Weight::Normal,
                Some(w * 0.86),
            );
            let telem_y = if self.base.config.clock_show_date && date_h > 0.0 {
                let date_pad_y = (date_font_size * 0.30).max(3.5);
                let sys_pad_y = (sys_font_size * 0.30).max(3.5);
                date_y1 + date_h * 0.5 + date_pad_y + 12.0 + sys_pad_y + sys_h * 0.5
            } else {
                clock_y + h_h + 32.0
            };
            let tc = self.base.oled_color(self.base.theme.text_muted_color(alpha * 0.95), 1.0);
            self.base.draw_text(
                cr,
                &telem_text,
                cx,
                telem_y,
                FONT_MONO,
                sys_font_size,
                tc,
                "center",
                Weight::Normal,
                false,
                Some(w * 0.86),
                true,
                true,
                0.72,
            );
        }
    }
}
