use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::BaseModeState;
use crate::modes::studio::{smooth_path, AmbientState, TAU};
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::ThemePalette;
use cairo::Context;
use std::f64::consts::PI;

pub struct TopographyMode {
    base: BaseModeState,
    amb: AmbientState,
}

impl TopographyMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        Self {
            base: BaseModeState::new(theme, config, monitor_index),
            amb: AmbientState::new(monitor_index),
        }
    }
}

impl ScreensaverMode for TopographyMode {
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
        let (cx, cy) = self.amb.anchor(&self.base, w, h);
        let fade = self.amb.fade(&self.base);
        let t = self.base.time * 0.075;
        let islands = [(-0.21, 0.05, 0.90, 20), (0.28, -0.11, 0.52, 12)];

        for (island, &(ox, oy, size, contours)) in islands.iter().enumerate() {
            let center_x = cx + w * ox;
            let center_y = cy + h * oy;
            let denom = (contours + 2) as f64;
            for contour in 0..contours {
                let level = (contour + 2) as f64 / denom;
                let mut points = Vec::with_capacity(64);
                for i in 0..64 {
                    let a = TAU * i as f64 / 64.0;
                    let relief = 1.0
                        + 0.14 * (a * 3.0 + t + island as f64).sin()
                        + 0.09 * (a * 5.0 - t * 0.6).cos()
                        + 0.05 * (a * 2.0 + t * 0.4).sin();
                    let rx = (w * 0.28).min(h * 0.38) * size * level * relief;
                    points.push((center_x + a.cos() * rx * 1.15, center_y + a.sin() * rx * 0.81));
                }
                smooth_path(cr, &points, true);
                let color = if contour % 5 == 0 {
                    self.base.theme.secondary
                } else {
                    self.base.theme.accent
                };
                let edge_fade = (PI * level).sin().max(0.0).sqrt();
                let fill_a = if contour % 5 == 0 { 0.04 } else { 0.015 };
                cr.set_source_rgba(color[0], color[1], color[2], fill_a * edge_fade * fade);
                let _ = cr.fill_preserve();

                let stroke_a = if contour % 5 == 0 { 0.88 } else { 0.52 };
                cr.set_source_rgba(color[0], color[1], color[2], stroke_a * edge_fade * fade);
                cr.set_line_width((if contour % 5 == 0 { 2.0 } else { 1.15 }) * scale);
                let _ = cr.stroke();
            }
        }
    }
}
