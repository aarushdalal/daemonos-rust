use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::{BaseModeState, FONT_MONO};
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::{with_alpha, ThemePalette};
use cairo::{Context, LinearGradient};
use chrono::Local;
use pango::Weight;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::f64::consts::PI;

struct DustParticle {
    x: f64,
    y: f64,
    r: f64,
    base_alpha: f64,
    speed_y: f64,
    phase: f64,
}

pub struct AuroraMode {
    base: BaseModeState,
    rng: StdRng,
    width: i32,
    height: i32,
    dust: Vec<DustParticle>,
    fade_in: f64,
}

impl AuroraMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        let mut m = Self {
            base: BaseModeState::new(theme, config, monitor_index),
            rng: StdRng::seed_from_u64(99_u64.wrapping_add((monitor_index as u64).wrapping_mul(777))),
            width: 1920,
            height: 1080,
            dust: Vec::new(),
            fade_in: 0.0,
        };
        m.init_dust();
        m
    }

    fn init_dust(&mut self) {
        self.rng = StdRng::seed_from_u64(
            99_u64.wrapping_add((self.base.monitor_index as u64).wrapping_mul(777)),
        );
        self.dust.clear();
        let w = self.width as f64;
        let h = self.height as f64;
        for _ in 0..self.base.config.aurora_dust_count {
            self.dust.push(DustParticle {
                x: self.rng.gen_range(0.0..w),
                y: self.rng.gen_range(0.0..h),
                r: self.rng.gen_range(1.0..2.2),
                base_alpha: self.rng.gen_range(0.2..0.6),
                speed_y: self.rng.gen_range(3.0..10.0),
                phase: self.rng.gen_range(0.0..(PI * 2.0)),
            });
        }
    }
}

impl ScreensaverMode for AuroraMode {
    fn target_fps(&self) -> u32 {
        20
    }

    fn on_resize(&mut self, width: i32, height: i32) {
        if width > 0 && height > 0 && (width != self.width || height != self.height) {
            self.width = width;
            self.height = height;
            self.init_dust();
        }
    }

    fn update(&mut self, dt: f64, _metrics: Option<&SystemMetrics>, _media: Option<&MediaInfo>) {
        self.base.update_base(dt);
        if self.fade_in < 1.0 {
            self.fade_in = (self.fade_in + dt * 1.2).min(1.0);
        }
        let w = self.width as f64;
        let h = self.height as f64;
        let time = self.base.time;
        for d in &mut self.dust {
            d.y -= d.speed_y * dt;
            d.x += (time * 0.4 + d.phase).sin() * 6.0 * dt;
            if d.y < -10.0 {
                d.y = h + 10.0;
                d.x = self.rng.gen_range(0.0..w);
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
        if width != self.width || height != self.height {
            self.on_resize(width, height);
        }
        self.base.clear_background(cr, width, height);

        let fade = self.fade_in * self.base.luminance_factor;
        let t = self.base.time * self.base.config.aurora_speed;
        let (w, h) = (width as f64, height as f64);

        let wave_configs = [
            (self.base.theme.accent, 0.42, 0.7, 0.0, 0.36),
            (self.base.theme.secondary, 0.34, 0.9, 1.4, 0.46),
            (self.base.theme.primary, 0.28, 0.6, 2.8, 0.30),
            (self.base.theme.bright_foreground, 0.20, 0.8, 4.2, 0.56),
        ];

        for &(color, alpha, freq, phase, y_ratio) in
            wave_configs.iter().take(self.base.config.aurora_wave_count)
        {
            cr.new_path();
            let base_y = h * y_ratio;
            let num_steps = 18;
            let step_w = w / (num_steps - 1) as f64;
            let mut pts = Vec::with_capacity(num_steps);
            for i in 0..num_steps {
                let x = i as f64 * step_w;
                let norm_x = x / w;
                let disp = (t * 1.3 + norm_x * freq * 4.2 + phase).sin() * (h * 0.14)
                    + (t * 0.75 - norm_x * 2.8).cos() * (h * 0.07)
                    + (t * 2.1 + norm_x * 7.0).sin() * (h * 0.02);
                pts.push((x, base_y + disp));
            }

            cr.move_to(0.0, h);
            cr.line_to(pts[0].0, pts[0].1);
            for i in 0..pts.len() - 1 {
                let p0 = pts[i];
                let p1 = pts[i + 1];
                cr.curve_to(p0.0, p0.1, (p0.0 + p1.0) * 0.5, (p0.1 + p1.1) * 0.5, p1.0, p1.1);
            }
            cr.line_to(w, h);
            cr.close_path();

            let grad = LinearGradient::new(0.0, base_y - h * 0.24, 0.0, base_y + h * 0.32);
            let c0 = with_alpha(color, 0.0);
            let c1 = self.base.oled_color(with_alpha(color, alpha * fade), 1.0);
            let c2 = self.base.oled_color(with_alpha(self.base.theme.accent, alpha * 0.50 * fade), 1.0);
            grad.add_color_stop_rgba(0.0, c0[0], c0[1], c0[2], c0[3]);
            grad.add_color_stop_rgba(0.35, c1[0], c1[1], c1[2], c1[3]);
            grad.add_color_stop_rgba(0.75, c2[0], c2[1], c2[2], c2[3]);
            grad.add_color_stop_rgba(1.0, 0.0, 0.0, 0.0, 0.0);
            let _ = cr.set_source(&grad);
            let _ = cr.fill();

            cr.new_path();
            cr.move_to(pts[0].0, pts[0].1);
            for i in 0..pts.len() - 1 {
                let p0 = pts[i];
                let p1 = pts[i + 1];
                cr.curve_to(p0.0, p0.1, (p0.0 + p1.0) * 0.5, (p0.1 + p1.1) * 0.5, p1.0, p1.1);
            }
            let crest = self.base.oled_color(with_alpha(color, (alpha * 1.45).min(0.75) * fade), 1.0);
            cr.set_source_rgba(crest[0], crest[1], crest[2], crest[3]);
            cr.set_line_width(1.6);
            let _ = cr.stroke();
        }

        for d in &self.dust {
            let pulse = 0.7 + 0.3 * (self.base.time * 2.0 + d.phase).sin();
            let cur_alpha = d.base_alpha * pulse * fade;
            let dc = self.base.oled_color(with_alpha(self.base.theme.accent, cur_alpha), 1.0);
            cr.set_source_rgba(dc[0], dc[1], dc[2], dc[3]);
            cr.arc(d.x, d.y, d.r, 0.0, PI * 2.0);
            let _ = cr.fill();
        }

        let time_str = Local::now().format("%H:%M").to_string();
        let watermark_x = (w - 96.0 + self.base.burn_x + self.base.jitter_x)
            .max(120.0)
            .min(w - 42.0);
        let watermark_y = (h - 74.0 + self.base.burn_y + self.base.jitter_y)
            .max(48.0)
            .min(h - 34.0);
        let wc = self.base.oled_color(self.base.theme.text_muted_color(0.85 * fade), 1.0);
        self.base.draw_text(
            cr,
            &time_str,
            watermark_x,
            watermark_y,
            FONT_MONO,
            14.0,
            wc,
            "right",
            Weight::Normal,
            false,
            None,
            true,
            true,
            0.68,
        );
    }
}
