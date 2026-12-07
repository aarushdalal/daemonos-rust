use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::BaseModeState;
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::{with_alpha, ThemePalette};
use cairo::{Context, LineCap};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::f64::consts::PI;

struct WarpStar {
    x: f64,
    y: f64,
    z: f64,
    prev_z: f64,
    color_idx: usize,
}

pub struct WarpMode {
    base: BaseModeState,
    rng: StdRng,
    width: i32,
    height: i32,
    fade_in: f64,
    max_z: f64,
    fov: f64,
    warp_speed: f64,
    stars: Vec<WarpStar>,
}

impl WarpMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        let warp_speed = config.warp_speed * 380.0;
        let mut m = Self {
            base: BaseModeState::new(theme, config, monitor_index),
            rng: StdRng::seed_from_u64(2026_u64.wrapping_add((monitor_index as u64).wrapping_mul(99))),
            width: 1920,
            height: 1080,
            fade_in: 0.0,
            max_z: 1000.0,
            fov: 420.0,
            warp_speed,
            stars: Vec::new(),
        };
        m.init_stars();
        m
    }

    fn init_stars(&mut self) {
        self.rng = StdRng::seed_from_u64(
            2026_u64.wrapping_add((self.base.monitor_index as u64).wrapping_mul(99)),
        );
        let count = self.base.config.warp_star_count.min(300);
        let spread = 1200.0;
        self.stars.clear();
        for _ in 0..count {
            let r: f64 = self.rng.r#gen();
            let color_idx = if r < 0.60 { 0 } else if r < 0.85 { 1 } else { 2 };
            let z = self.rng.gen_range(10.0..self.max_z);
            self.stars.push(WarpStar {
                x: self.rng.gen_range(-spread..spread),
                y: self.rng.gen_range(-spread..spread),
                z,
                prev_z: z,
                color_idx,
            });
        }
    }
}

impl ScreensaverMode for WarpMode {
    fn target_fps(&self) -> u32 {
        45
    }

    fn on_resize(&mut self, width: i32, height: i32) {
        if width > 0 && height > 0 {
            self.width = width;
            self.height = height;
        }
    }

    fn update(&mut self, dt: f64, _metrics: Option<&SystemMetrics>, _media: Option<&MediaInfo>) {
        self.base.update_base(dt);
        if self.fade_in < 1.0 {
            self.fade_in = (self.fade_in + dt * 1.5).min(1.0);
        }
        let pulse = 1.0 + 0.25 * (self.base.time * 0.4).sin();
        let eff_speed = self.warp_speed * pulse;
        let spread = 1200.0;
        for s in &mut self.stars {
            s.prev_z = s.z;
            s.z -= eff_speed * dt;
            if s.z <= 4.0 {
                s.z = self.max_z;
                s.prev_z = self.max_z;
                s.x = self.rng.gen_range(-spread..spread);
                s.y = self.rng.gen_range(-spread..spread);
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
        let (w, h) = (width as f64, height as f64);
        let vp_x = w * 0.5 + (self.base.time * 0.22).sin() * 50.0 + self.base.burn_x + self.base.jitter_x;
        let vp_y = h * 0.5 + (self.base.time * 0.18).cos() * 35.0 + self.base.burn_y + self.base.jitter_y;

        let streak_mult = self.base.config.warp_streak_length;
        let pals = [
            self.base.theme.accent,
            self.base.theme.secondary,
            self.base.theme.dark_accent,
        ];
        cr.set_line_cap(LineCap::Round);

        for s in &self.stars {
            if s.z <= 0.0 {
                continue;
            }
            let factor = self.fov / s.z;
            let px = vp_x + s.x * factor;
            let py = vp_y + s.y * factor;
            let prev_factor = self.fov / (s.prev_z * streak_mult).max(1.0);
            let prev_px = vp_x + s.x * prev_factor;
            let prev_py = vp_y + s.y * prev_factor;
            if px < -50.0 || px > w + 50.0 || py < -50.0 || py > h + 50.0 {
                continue;
            }
            let norm_depth = 1.0 - (s.z / self.max_z);
            let alpha = norm_depth.powf(1.5) * fade;
            let line_w = (norm_depth.powf(2.0) * 3.5).max(0.8);
            let col = pals[s.color_idx];
            let lc = self.base.oled_color(with_alpha(col, alpha), 1.0);
            cr.set_source_rgba(lc[0], lc[1], lc[2], lc[3]);
            cr.set_line_width(line_w);
            cr.move_to(prev_px, prev_py);
            cr.line_to(px, py);
            let _ = cr.stroke();

            if norm_depth > 0.65 {
                cr.arc(px, py, line_w * 0.65, 0.0, PI * 2.0);
                let fc = self.base.oled_color(with_alpha(self.base.theme.foreground, alpha), 1.0);
                cr.set_source_rgba(fc[0], fc[1], fc[2], fc[3]);
                let _ = cr.fill();
            }
        }
    }
}
