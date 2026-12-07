use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::BaseModeState;
use crate::modes::studio::{halo, smooth_path, AmbientState, TAU};
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::ThemePalette;
use cairo::Context;

const ORBITS: [(f64, f64, f64, f64); 4] = [
    (0.29, 0.12, 0.36, 0.25),
    (0.48, 0.18, 0.22, -0.3),
    (0.70, 0.14, 0.13, 0.42),
    (0.94, 0.23, 0.08, -0.12),
];

pub struct CelestialOrbitMode {
    base: BaseModeState,
    amb: AmbientState,
}

impl CelestialOrbitMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        Self {
            base: BaseModeState::new(theme, config, monitor_index),
            amb: AmbientState::new(monitor_index),
        }
    }

    fn position(a: f64, eccentricity: f64, orientation: f64, mean: f64) -> (f64, f64) {
        let mut e_ang = mean;
        for _ in 0..5 {
            e_ang -= (e_ang - eccentricity * e_ang.sin() - mean) / (1.0 - eccentricity * e_ang.cos());
        }
        let x = a * (e_ang.cos() - eccentricity);
        let y = a * (1.0 - eccentricity * eccentricity).sqrt() * e_ang.sin();
        (
            x * orientation.cos() - y * orientation.sin(),
            (x * orientation.sin() + y * orientation.cos()) * 0.55,
        )
    }
}

impl ScreensaverMode for CelestialOrbitMode {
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
        self.amb.starfield(&self.base, cr, w, h, 0.6);
        let (cx, cy) = self.amb.anchor(&self.base, w, h);
        let fade = self.amb.fade(&self.base);
        let base_r = (w * 0.39).min(h * 0.57);
        let colors = [
            self.base.theme.accent,
            self.base.theme.secondary,
            self.base.theme.bright_foreground,
        ];

        halo(cr, cx, cy, 58.0 * scale, colors[0], 0.45 * fade);
        halo(cr, cx, cy, 24.0 * scale, colors[1], 0.55 * fade);
        cr.arc(cx, cy, 6.0 * scale, 0.0, TAU);
        cr.set_source_rgba(colors[2][0], colors[2][1], colors[2][2], 0.92 * fade);
        let _ = cr.fill();

        for (index, &(size, e, speed, orientation)) in ORBITS.iter().enumerate() {
            let color = colors[index % 3];
            let at = |mean: f64| -> (f64, f64) {
                let (x, y) = Self::position(base_r * size, e, orientation, mean);
                (cx + x, cy + y)
            };
            let guide: Vec<(f64, f64)> = (0..128).map(|i| at(TAU * i as f64 / 128.0)).collect();
            smooth_path(cr, &guide, true);
            cr.set_source_rgba(color[0], color[1], color[2], 0.32 * fade);
            cr.set_line_width(1.15 * scale);
            let _ = cr.stroke();

            let mean = self.base.time * speed + index as f64 * 1.6;
            for i in 0..48 {
                let p = at(mean - (48 - i) as f64 * 0.11);
                let q = at(mean - (47 - i) as f64 * 0.11);
                let f = (i + 1) as f64 / 48.0;
                cr.move_to(p.0, p.1);
                cr.line_to(q.0, q.1);
                cr.set_source_rgba(color[0], color[1], color[2], f * f * 0.85 * fade);
                cr.set_line_width((1.1 + f * 2.4) * scale);
                let _ = cr.stroke();
            }
            let (x, y) = at(mean);
            halo(cr, x, y, (18.0 + index as f64 * 3.0) * scale, color, 0.52 * fade);
            cr.arc(x, y, (4.2 + index as f64 * 0.65) * scale, 0.0, TAU);
            cr.set_source_rgba(color[0], color[1], color[2], 0.95 * fade);
            let _ = cr.fill();
            cr.arc(x, y, (1.8 + index as f64 * 0.25) * scale, 0.0, TAU);
            cr.set_source_rgba(colors[2][0], colors[2][1], colors[2][2], 0.85 * fade);
            let _ = cr.fill();
        }
    }
}
