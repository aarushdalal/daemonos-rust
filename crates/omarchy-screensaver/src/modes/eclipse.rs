use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::BaseModeState;
use crate::modes::studio::{halo, smooth_path, AmbientState, TAU};
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::ThemePalette;
use cairo::{Context, LinearGradient};

pub struct EclipseMode {
    base: BaseModeState,
    amb: AmbientState,
}

impl EclipseMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        Self {
            base: BaseModeState::new(theme, config, monitor_index),
            amb: AmbientState::new(monitor_index),
        }
    }
}

impl ScreensaverMode for EclipseMode {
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
        self.amb.starfield(&self.base, cr, w, h, 0.8);
        let (cx, cy) = self.amb.anchor(&self.base, w, h);
        let radius = w.min(h) * 0.205;
        let color = self.base.theme.accent;
        let second = self.base.theme.secondary;
        let bright = self.base.theme.bright_foreground;
        let t = self.base.time * 0.14;
        let fade = self.amb.fade(&self.base);

        halo(cr, cx, cy, radius * 3.1, color, 0.24 * fade);
        halo(cr, cx, cy, radius * 1.9, second, 0.34 * fade);
        halo(cr, cx, cy, radius * 1.32, bright, 0.28 * fade);

        for ring in (0..14).rev() {
            let mut points = Vec::with_capacity(96);
            let rf = ring as f64;
            for i in 0..96 {
                let a = TAU * i as f64 / 96.0;
                let flare = (0.5 + 0.5 * (a * 7.0 + t).sin()).powf(2.6);
                let prominence = (0.5 + 0.5 * (a * 11.0 - t * 1.3).cos()).powi(4);
                let ripple = (a * 3.0 - t).sin() * 0.045 + (a * 13.0 + t * 1.4).sin() * 0.012;
                let rr = radius
                    * (1.03
                        + rf * 0.032
                        + ripple * rf / 13.0
                        + flare * 0.14 * rf / 13.0
                        + prominence * 0.09 * rf / 13.0);
                points.push((cx + a.cos() * rr, cy + a.sin() * rr));
            }
            smooth_path(cr, &points, true);
            let c = if ring % 3 == 0 {
                second
            } else if ring < 3 {
                bright
            } else {
                color
            };
            let a = (0.08 + 0.52 * (1.0 - rf / 14.0).powf(2.4)) * fade;
            cr.set_source_rgba(c[0], c[1], c[2], a);
            cr.set_line_width((1.2 + rf * 0.12) * scale);
            let _ = cr.stroke();
        }

        cr.new_path();
        cr.arc(cx, cy, radius, 0.0, TAU);
        if self.base.config.oled_mode && self.base.theme.is_dark {
            cr.set_source_rgba(0.0, 0.0, 0.0, 1.0);
        } else {
            let b = self.base.theme.background;
            cr.set_source_rgba(b[0], b[1], b[2], 1.0);
        }
        let _ = cr.fill();

        let rim = LinearGradient::new(cx - radius, cy - radius, cx + radius, cy + radius);
        rim.add_color_stop_rgba(0.0, bright[0], bright[1], bright[2], 0.92 * fade);
        rim.add_color_stop_rgba(0.35, second[0], second[1], second[2], 0.72 * fade);
        rim.add_color_stop_rgba(0.70, color[0], color[1], color[2], 0.45 * fade);
        rim.add_color_stop_rgba(1.0, bright[0], bright[1], bright[2], 0.80 * fade);
        cr.arc(cx, cy, radius * 1.004, 0.0, TAU);
        cr.set_line_width(2.6 * scale);
        let _ = cr.set_source(&rim);
        let _ = cr.stroke();

        let a = -0.7 + (t * 0.6).sin() * 0.5;
        let dx = cx + a.cos() * radius;
        let dy = cy + a.sin() * radius;
        halo(cr, dx, dy, radius * 0.24, second, 0.72 * fade);
        halo(cr, dx, dy, radius * 0.09, bright, 0.92 * fade);
    }
}
