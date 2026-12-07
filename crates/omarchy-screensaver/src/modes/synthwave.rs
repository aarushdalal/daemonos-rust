use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::BaseModeState;
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::ThemePalette;
use cairo::{Context, LinearGradient};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::f64::consts::PI;

struct Star {
    x: f64,
    y: f64,
    size: f64,
    alpha: f64,
    twinkle_speed: f64,
}

pub struct SynthwaveMode {
    base: BaseModeState,
    width: i32,
    height: i32,
    fade_in: f64,
    grid_scroll: f64,
    scroll_speed: f64,
    stars: Vec<Star>,
    mountains: Vec<(f64, f64)>,
}

impl SynthwaveMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        let mut m = Self {
            base: BaseModeState::new(theme, config, monitor_index),
            width: 1920,
            height: 1080,
            fade_in: 0.0,
            grid_scroll: 0.0,
            scroll_speed: 0.45,
            stars: Vec::new(),
            mountains: Vec::new(),
        };
        m.init_env(1920, 1080);
        m
    }

    fn init_env(&mut self, width: i32, height: i32) {
        let mut rng = StdRng::seed_from_u64(
            88_u64.wrapping_add((self.base.monitor_index as u64).wrapping_mul(999)),
        );
        let (w, h) = (width as f64, height as f64);
        let horizon_y = h * 0.54;
        self.stars.clear();
        for _ in 0..70 {
            self.stars.push(Star {
                x: rng.gen_range(0.0..w),
                y: rng.gen_range(0.0..(horizon_y - 20.0).max(1.0)),
                size: rng.gen_range(0.8..1.8),
                alpha: rng.gen_range(0.15..0.45),
                twinkle_speed: rng.gen_range(1.2..3.0),
            });
        }
        self.mountains.clear();
        let pts = 24;
        let dx = w / (pts - 1) as f64;
        for i in 0..pts {
            let mx = i as f64 * dx;
            let peak = (i as f64 * 0.7).sin() * 35.0 + (i as f64 * 1.3).cos() * 20.0;
            let my = horizon_y - 10.0 - peak.abs();
            self.mountains.push((mx, my));
        }
    }
}

impl ScreensaverMode for SynthwaveMode {
    fn target_fps(&self) -> u32 {
        45
    }

    fn on_resize(&mut self, width: i32, height: i32) {
        if width > 0 && height > 0 && (width != self.width || height != self.height) {
            self.width = width;
            self.height = height;
            self.init_env(width, height);
        }
    }

    fn update(&mut self, dt: f64, _metrics: Option<&SystemMetrics>, _media: Option<&MediaInfo>) {
        self.base.update_base(dt);
        if self.fade_in < 1.0 {
            self.fade_in = (self.fade_in + dt * 1.5).min(1.0);
        }
        self.grid_scroll = (self.grid_scroll + dt * self.scroll_speed) % 1.0;
    }

    fn update_theme(&mut self, theme: &ThemePalette) {
        self.base.update_theme(theme);
    }

    fn update_config(&mut self, config: &Config) {
        self.base.update_config(config);
    }

    fn render(&mut self, cr: &Context, width: i32, height: i32, scale: f64) {
        if width != self.width || height != self.height {
            self.on_resize(width, height);
        }
        self.base.clear_background(cr, width, height);

        let fade = self.fade_in * self.base.luminance_factor;
        let (w, h) = (width as f64, height as f64);
        let horizon_y = h * 0.54;
        let center_x = w * 0.5;

        let fg = self.base.theme.foreground;
        for s in &self.stars {
            let twinkle = 0.5 + 0.5 * (self.base.time * s.twinkle_speed + s.x).sin();
            cr.set_source_rgba(fg[0], fg[1], fg[2], s.alpha * twinkle * fade);
            cr.arc(s.x, s.y, s.size * scale, 0.0, PI * 2.0);
            let _ = cr.fill();
        }

        let sun_r = w.min(h) * 0.14;
        let sun_y = horizon_y - sun_r * 0.45;
        let acc = self.base.theme.accent;
        let pri = self.base.theme.primary;

        let _ = cr.save();
        cr.arc(center_x, sun_y, sun_r, 0.0, PI * 2.0);
        cr.clip();

        let grad = LinearGradient::new(center_x, sun_y - sun_r, center_x, sun_y + sun_r);
        grad.add_color_stop_rgba(0.0, pri[0], pri[1], pri[2], 0.65 * fade);
        grad.add_color_stop_rgba(1.0, acc[0], acc[1], acc[2], 0.40 * fade);
        let _ = cr.set_source(&grad);
        let _ = cr.paint();

        let sky_cut = if self.base.config.oled_mode && self.base.theme.is_dark {
            [0.0, 0.0, 0.0]
        } else {
            [
                self.base.theme.background[0],
                self.base.theme.background[1],
                self.base.theme.background[2],
            ]
        };
        cr.set_source_rgba(sky_cut[0], sky_cut[1], sky_cut[2], 1.0);
        let blind_count = 9;
        for b in 0..blind_count {
            let rel_y = b as f64 / blind_count as f64;
            let blind_h = (1.5 + rel_y * 7.0) * scale;
            let by = sun_y + (rel_y * sun_r * 1.1) - (sun_r * 0.1);
            cr.rectangle(center_x - sun_r - 10.0, by, (sun_r + 10.0) * 2.0, blind_h);
            let _ = cr.fill();
        }
        let _ = cr.restore();

        cr.set_source_rgba(sky_cut[0], sky_cut[1], sky_cut[2], 1.0);
        cr.set_line_width(1.2 * scale);
        if !self.mountains.is_empty() {
            cr.move_to(0.0, horizon_y);
            for &(mx, my) in &self.mountains {
                cr.line_to(mx, my);
            }
            cr.line_to(w, horizon_y);
            cr.close_path();
            let _ = cr.fill();
        }

        cr.set_line_width(1.0 * scale);
        let num_rays = 22;
        let ray_spread = w * 1.4;
        for r_idx in 0..=num_rays {
            let fraction = r_idx as f64 / num_rays as f64;
            let bottom_x = (center_x - ray_spread * 0.5) + fraction * ray_spread;
            let lg = LinearGradient::new(center_x, horizon_y, bottom_x, h);
            lg.add_color_stop_rgba(0.0, acc[0], acc[1], acc[2], 0.05 * fade);
            lg.add_color_stop_rgba(0.7, acc[0], acc[1], acc[2], 0.32 * fade);
            lg.add_color_stop_rgba(1.0, pri[0], pri[1], pri[2], 0.45 * fade);
            let _ = cr.set_source(&lg);
            cr.move_to(center_x, horizon_y);
            cr.line_to(bottom_x, h);
            let _ = cr.stroke();
        }

        let num_rungs = 18;
        let grid_h = h - horizon_y;
        for r_idx in 0..num_rungs {
            let progress = (r_idx as f64 + self.grid_scroll) / num_rungs as f64;
            let depth_pos = progress.powf(2.2);
            let ry = horizon_y + depth_pos * grid_h;
            let alpha = (0.05 + 0.38 * depth_pos) * fade;
            cr.set_source_rgba(acc[0], acc[1], acc[2], alpha);
            cr.move_to(0.0, ry);
            cr.line_to(w, ry);
            let _ = cr.stroke();
        }

        cr.set_source_rgba(acc[0], acc[1], acc[2], 0.35 * fade);
        cr.set_line_width(1.2 * scale);
        cr.move_to(0.0, horizon_y);
        cr.line_to(w, horizon_y);
        let _ = cr.stroke();
    }
}
