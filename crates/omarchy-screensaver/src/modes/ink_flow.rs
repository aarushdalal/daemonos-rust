use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::BaseModeState;
use crate::modes::studio::{smooth_path, AmbientState};
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::ThemePalette;
use cairo::{Context, LinearGradient};
use std::f64::consts::PI;

pub struct InkFlowMode {
    base: BaseModeState,
    amb: AmbientState,
}

impl InkFlowMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        Self {
            base: BaseModeState::new(theme, config, monitor_index),
            amb: AmbientState::new(monitor_index),
        }
    }
}

impl ScreensaverMode for InkFlowMode {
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
        let t = self.base.time * 0.22;

        for layer in 0..2 {
            let color = if layer == 0 {
                self.base.theme.accent
            } else {
                self.base.theme.secondary
            };
            let mut all_strands = Vec::with_capacity(14);
            for strand in 0..14 {
                let v = strand as f64 / 13.0;
                let mut points = Vec::with_capacity(29);
                for i in 0..29 {
                    let u = i as f64 / 28.0;
                    let x = (u - 0.5) * w * 1.12 + cx;
                    let envelope = (PI * u).sin().max(0.0).powf(0.7);
                    let fold = (u * 5.2 + t + layer as f64 * 2.4).sin();
                    let ripple = (u * 10.5 - t * 0.7 + v * 2.5).cos();
                    let y = cy
                        + h * (0.19 * fold
                            + (v - 0.5) * 0.38 * envelope * (0.5 + 0.5 * ripple)
                            + layer as f64 * 0.10
                            - 0.04);
                    points.push((x, y));
                }
                all_strands.push((v, points));
            }
            if !all_strands.is_empty() {
                let mut poly = all_strands[0].1.clone();
                poly.extend(all_strands[all_strands.len() - 1].1.iter().rev().copied());
                smooth_path(cr, &poly, true);
                let fg = LinearGradient::new(0.0, 0.0, w, 0.0);
                fg.add_color_stop_rgba(0.0, color[0], color[1], color[2], 0.0);
                fg.add_color_stop_rgba(0.5, color[0], color[1], color[2], 0.16 * fade);
                fg.add_color_stop_rgba(1.0, color[0], color[1], color[2], 0.0);
                let _ = cr.set_source(&fg);
                let _ = cr.fill();
            }
            for (v, points) in &all_strands {
                smooth_path(cr, points, false);
                let grad = LinearGradient::new(0.0, 0.0, w, 0.0);
                let alpha = (0.32 + 0.55 * (PI * v).sin().powi(2)) * fade;
                grad.add_color_stop_rgba(0.0, color[0], color[1], color[2], 0.0);
                grad.add_color_stop_rgba(0.22, color[0], color[1], color[2], alpha * 0.7);
                grad.add_color_stop_rgba(0.55, color[0], color[1], color[2], alpha);
                grad.add_color_stop_rgba(1.0, color[0], color[1], color[2], 0.0);
                let _ = cr.set_source(&grad);
                cr.set_line_width((1.2 + 0.9 * (v * PI).sin()) * scale);
                let _ = cr.stroke();
            }
        }
    }
}
