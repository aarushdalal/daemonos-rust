use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::BaseModeState;
use crate::modes::studio::{halo, AmbientState, TAU};
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::ThemePalette;
use cairo::Context;
use std::f64::consts::PI;

pub struct QuantumHelixMode {
    base: BaseModeState,
    amb: AmbientState,
}

impl QuantumHelixMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        Self {
            base: BaseModeState::new(theme, config, monitor_index),
            amb: AmbientState::new(monitor_index),
        }
    }
}

#[derive(Clone, Copy)]
enum SegKind {
    Strand,
    Bond,
    Node,
}

impl ScreensaverMode for QuantumHelixMode {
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
        let radius = w.min(h) * 0.17;
        let length = h * 0.76;
        let t = self.base.time * 0.32;
        let colors = [self.base.theme.accent, self.base.theme.secondary];

        let point = |u: f64, strand: usize| -> (f64, f64, f64) {
            let a = u * TAU * 1.65 + t + (strand as f64) * PI;
            (cx + a.cos() * radius, cy + (u - 0.5) * length, a.sin())
        };

        let mut segments: Vec<(f64, SegKind, (f64, f64, f64), (f64, f64, f64), usize, f64)> =
            Vec::with_capacity(280 + 93);
        for strand in 0..2 {
            for i in 0..140 {
                let u = i as f64 / 140.0;
                let v = (i + 1) as f64 / 140.0;
                let p = point(u, strand);
                let q = point(v, strand);
                segments.push(((p.2 + q.2) * 0.5, SegKind::Strand, p, q, strand, u));
            }
        }
        for i in 0..31 {
            let u = i as f64 / 30.0;
            let p = point(u, 0);
            let q = point(u, 1);
            segments.push((0.0, SegKind::Bond, p, q, i % 2, u));
            segments.push((p.2, SegKind::Node, p, p, 0, u));
            segments.push((q.2, SegKind::Node, q, q, 1, u));
        }

        segments.sort_by(|a, b| a.0.total_cmp(&b.0));

        for (depth, kind, p, q, strand, u) in segments {
            let taper = (u.min(1.0 - u) * 12.0 + 0.25).min(1.0);
            let alpha = (0.34 + 0.60 * (depth + 1.0) * 0.5) * fade * taper;
            let c = colors[strand];
            match kind {
                SegKind::Node => {
                    let r = (2.4 + (depth + 1.0) * 1.3) * scale;
                    halo(cr, p.0, p.1, r * 4.2, c, alpha * 0.45);
                    cr.new_path();
                    cr.arc(p.0, p.1, r, 0.0, TAU);
                    cr.set_source_rgba(c[0], c[1], c[2], alpha);
                    let _ = cr.fill();
                }
                SegKind::Strand => {
                    cr.set_source_rgba(c[0], c[1], c[2], alpha * 0.28);
                    cr.set_line_width(5.2 * scale);
                    cr.move_to(p.0, p.1);
                    cr.line_to(q.0, q.1);
                    let _ = cr.stroke();

                    cr.set_source_rgba(c[0], c[1], c[2], alpha * 0.95);
                    cr.set_line_width(2.6 * scale);
                    cr.move_to(p.0, p.1);
                    cr.line_to(q.0, q.1);
                    let _ = cr.stroke();
                }
                SegKind::Bond => {
                    cr.set_source_rgba(c[0], c[1], c[2], alpha * 0.75);
                    cr.set_line_width(1.35 * scale);
                    cr.move_to(p.0, p.1);
                    cr.line_to(q.0, q.1);
                    let _ = cr.stroke();
                }
            }
        }
    }
}
