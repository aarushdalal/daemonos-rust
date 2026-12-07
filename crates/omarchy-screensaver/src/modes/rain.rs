use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::BaseModeState;
use crate::modes::studio::{halo, AmbientState, TAU};
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::ThemePalette;
use cairo::{Context, LinearGradient};
use rand::Rng;

pub struct RainMode {
    base: BaseModeState,
    amb: AmbientState,
    lights: Vec<(f64, f64, f64, usize, f64)>,
    drops: Vec<(f64, f64, f64, f64, f64)>,
}

impl RainMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        let mut amb = AmbientState::new(monitor_index);
        let lights = (0..16)
            .map(|_| {
                (
                    amb.rng.r#gen(),
                    amb.rng.gen_range(0.38..0.70),
                    amb.rng.gen_range(10.0..32.0),
                    amb.rng.gen_range(0..3),
                    amb.rng.r#gen::<f64>() * TAU,
                )
            })
            .collect();
        let drops = (0..90)
            .map(|_| {
                (
                    amb.rng.r#gen(),
                    amb.rng.r#gen(),
                    amb.rng.gen_range(0.012..0.055),
                    amb.rng.gen_range(0.55..1.5),
                    amb.rng.r#gen::<f64>() * TAU,
                )
            })
            .collect();
        Self {
            base: BaseModeState::new(theme, config, monitor_index),
            amb,
            lights,
            drops,
        }
    }
}

impl ScreensaverMode for RainMode {
    fn target_fps(&self) -> u32 {
        30
    }

    fn on_resize(&mut self, width: i32, height: i32) {
        if width > 0 && height > 0 {
            self.amb.width = width;
            self.amb.height = height;
        }
    }

    fn update(&mut self, dt: f64, _metrics: Option<&SystemMetrics>, _media: Option<&MediaInfo>) {
        self.base.update_base(dt);
        self.amb.update(dt);
    }

    fn update_theme(&mut self, theme: &ThemePalette) {
        self.base.update_theme(theme);
    }

    fn update_config(&mut self, config: &Config) {
        self.base.update_config(config);
    }

    fn render(&mut self, cr: &Context, width: i32, height: i32, scale: f64) {
        self.base.clear_background(cr, width, height);
        let (w, h) = (width as f64, height as f64);
        let fade = self.amb.fade(&self.base);
        let acc = self.base.theme.accent;
        let sec = self.base.theme.secondary;
        let bri = self.base.theme.bright_foreground;
        let colors = [acc, sec, bri];

        for &(u, v, radius, c, phase) in &self.lights {
            let x = u * w + (self.base.time * 0.05 + phase).sin() * w * 0.010;
            let y = v * h;
            let r = radius * w.min(h) / 864.0;
            let alpha = (0.38 + 0.08 * (self.base.time * 0.25 + phase).sin()) * fade;
            halo(cr, x, y, r * 2.5, colors[c], alpha);
            let _ = cr.save();
            cr.translate(x, h * 0.83);
            cr.scale(0.32, 2.5);
            halo(cr, 0.0, 0.0, r * 1.7, colors[c], alpha * 0.42);
            let _ = cr.restore();
        }

        for &(u, v, speed, size, phase) in &self.drops {
            let y = ((v + self.base.time * speed) % 1.15 - 0.075) * h;
            let x = u * w + (self.base.time * 0.16 + phase).sin() * 2.5 * scale;
            let length = (10.0 + speed * 580.0) * scale;
            let grad = LinearGradient::new(x, y - length, x, y);
            grad.add_color_stop_rgba(0.0, acc[0], acc[1], acc[2], 0.0);
            grad.add_color_stop_rgba(0.6, sec[0], sec[1], sec[2], 0.34 * fade);
            grad.add_color_stop_rgba(1.0, bri[0], bri[1], bri[2], 0.62 * fade);
            let _ = cr.set_source(&grad);
            cr.set_line_width(size * 1.45 * scale);
            cr.move_to(x + length * 0.06, y - length);
            cr.line_to(x, y);
            let _ = cr.stroke();

            halo(cr, x, y, size * 3.5 * scale, acc, 0.28 * fade);
            cr.new_path();
            cr.arc(x, y, size * 1.35 * scale, 0.0, TAU);
            cr.set_source_rgba(bri[0], bri[1], bri[2], 0.56 * fade);
            let _ = cr.fill();
        }
    }
}
