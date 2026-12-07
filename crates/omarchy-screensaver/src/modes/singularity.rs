use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::BaseModeState;
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::{with_alpha, ThemePalette};
use cairo::{Context, RadialGradient};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::f64::consts::PI;

struct PlasmaParticle {
    r: f64,
    theta: f64,
    size: f64,
    angular_velocity: f64,
}

pub struct SingularityMode {
    base: BaseModeState,
    rng: StdRng,
    fade_in: f64,
    particles: Vec<PlasmaParticle>,
}

impl SingularityMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        let mut m = Self {
            base: BaseModeState::new(theme, config, monitor_index),
            rng: StdRng::seed_from_u64(4242_u64.wrapping_add((monitor_index as u64).wrapping_mul(13))),
            fade_in: 0.0,
            particles: Vec::new(),
        };
        m.init_disk();
        m
    }

    fn init_disk(&mut self) {
        self.rng = StdRng::seed_from_u64(
            4242_u64.wrapping_add((self.base.monitor_index as u64).wrapping_mul(13)),
        );
        let count = self.base.config.singularity_particle_count.min(220);
        self.particles.clear();
        for _ in 0..count {
            let r = self.rng.gen_range(65.0..320.0);
            let theta = self.rng.gen_range(0.0..(PI * 2.0));
            let size = self.rng.gen_range(1.2..2.8);
            let _c: f64 = self.rng.r#gen();
            self.particles.push(PlasmaParticle {
                r,
                theta,
                size,
                angular_velocity: 2.8 / (r * 0.015).sqrt(),
            });
        }
    }
}

impl ScreensaverMode for SingularityMode {
    fn target_fps(&self) -> u32 {
        40
    }

    fn update(&mut self, dt: f64, _metrics: Option<&SystemMetrics>, _media: Option<&MediaInfo>) {
        self.base.update_base(dt);
        if self.fade_in < 1.0 {
            self.fade_in = (self.fade_in + dt * 1.5).min(1.0);
        }
        let speed_scale = self.base.config.singularity_swirl_speed;
        for p in &mut self.particles {
            p.theta += p.angular_velocity * speed_scale * dt;
            p.r -= 2.0 * dt;
            if p.r < 62.0 {
                p.r = self.rng.gen_range(300.0..340.0);
                p.theta = self.rng.gen_range(0.0..(PI * 2.0));
                p.angular_velocity = 2.8 / (p.r * 0.015).sqrt();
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
        let cx = width as f64 * 0.5 + self.base.burn_x + self.base.jitter_x;
        let cy = height as f64 * 0.5 + self.base.burn_y + self.base.jitter_y;

        let eh_r = 52.0;
        let tilt_sin = self.base.config.singularity_disk_tilt;
        let pals = [
            self.base.theme.accent,
            self.base.theme.secondary,
            self.base.theme.dark_accent,
        ];

        let lens = RadialGradient::new(cx, cy, eh_r * 0.9, cx, cy, eh_r * 2.2);
        let lc0 = self.base.oled_color(with_alpha(self.base.theme.accent, 0.55 * fade), 1.0);
        let lc1 = self.base.oled_color(with_alpha(self.base.theme.dark_accent, 0.30 * fade), 1.0);
        lens.add_color_stop_rgba(0.0, lc0[0], lc0[1], lc0[2], lc0[3]);
        lens.add_color_stop_rgba(0.4, lc1[0], lc1[1], lc1[2], lc1[3]);
        lens.add_color_stop_rgba(1.0, 0.0, 0.0, 0.0, 0.0);
        let _ = cr.set_source(&lens);
        cr.arc(cx, cy, eh_r * 2.2, 0.0, PI * 2.0);
        let _ = cr.fill();

        for p in &self.particles {
            let raw_x = p.r * p.theta.cos();
            let raw_y = p.r * p.theta.sin();
            let doppler = 0.5 + 0.5 * (-p.theta.cos());
            let brightness = (0.35 + 0.85 * doppler) * fade;
            let proj_x = cx + raw_x;
            let mut proj_y = cy + raw_y * tilt_sin;
            if raw_y < 0.0 && raw_x.abs() < eh_r * 2.5 {
                let lens_dist = (raw_x * raw_x + raw_y * raw_y).sqrt();
                proj_y -= (eh_r * 1.4) * (1.0 - (lens_dist / (eh_r * 3.0)).min(1.0));
            }
            let pr = p.size * (0.8 + 0.4 * doppler);
            let col = pals[if doppler > 0.6 { 0 } else if doppler > 0.3 { 1 } else { 2 }];

            let pc = self.base.oled_color(with_alpha(col, brightness), 1.0);
            cr.set_source_rgba(pc[0], pc[1], pc[2], pc[3]);
            cr.arc(proj_x, proj_y, pr, 0.0, PI * 2.0);
            let _ = cr.fill();

            let wake_dx = p.theta.sin() * pr * 2.2;
            let wake_dy = -p.theta.cos() * pr * 2.2 * tilt_sin;
            let wc = self.base.oled_color(with_alpha(col, brightness * 0.35), 1.0);
            cr.set_source_rgba(wc[0], wc[1], wc[2], wc[3]);
            cr.set_line_width(pr * 0.9);
            cr.move_to(proj_x, proj_y);
            cr.line_to(proj_x + wake_dx, proj_y + wake_dy);
            let _ = cr.stroke();
        }

        cr.arc(cx, cy, eh_r * 1.12, 0.0, PI * 2.0);
        let rc = self.base.oled_color(with_alpha(self.base.theme.foreground, 0.85 * fade), 1.0);
        cr.set_source_rgba(rc[0], rc[1], rc[2], rc[3]);
        cr.set_line_width(2.2);
        let _ = cr.stroke();

        cr.arc(cx, cy, eh_r * 1.28, 0.0, PI * 2.0);
        let dc = self.base.oled_color(with_alpha(self.base.theme.accent, 0.40 * fade), 1.0);
        cr.set_source_rgba(dc[0], dc[1], dc[2], dc[3]);
        cr.set_line_width(1.2);
        let _ = cr.stroke();

        cr.arc(cx, cy, eh_r, 0.0, PI * 2.0);
        cr.set_source_rgba(0.0, 0.0, 0.0, 1.0);
        let _ = cr.fill();
    }
}
