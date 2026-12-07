use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::BaseModeState;
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::{with_alpha, ThemePalette};
use cairo::{Context, LinearGradient};
use std::f64::consts::PI;

pub struct GeometryMode {
    base: BaseModeState,
    fade_in: f64,
    angle_xw: f64,
    angle_yz: f64,
    angle_xy: f64,
    vertices_4d: Vec<[f64; 4]>,
    edges: Vec<(usize, usize)>,
}

impl GeometryMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        let mut vertices_4d = Vec::with_capacity(16);
        for x in [-1.0, 1.0] {
            for y in [-1.0, 1.0] {
                for z in [-1.0, 1.0] {
                    for w in [-1.0, 1.0] {
                        vertices_4d.push([x, y, z, w]);
                    }
                }
            }
        }
        let mut edges = Vec::with_capacity(32);
        for i in 0..16 {
            for j in (i + 1)..16 {
                let diff: usize = (0..4)
                    .filter(|&k| vertices_4d[i][k] != vertices_4d[j][k])
                    .count();
                if diff == 1 {
                    edges.push((i, j));
                }
            }
        }
        Self {
            base: BaseModeState::new(theme, config, monitor_index),
            fade_in: 0.0,
            angle_xw: 0.0,
            angle_yz: 0.0,
            angle_xy: 0.0,
            vertices_4d,
            edges,
        }
    }

    fn rotate_4d(&self, v: [f64; 4]) -> [f64; 4] {
        let [x, y, z, w] = v;
        let (cos_xw, sin_xw) = (self.angle_xw.cos(), self.angle_xw.sin());
        let x1 = x * cos_xw - w * sin_xw;
        let w1 = x * sin_xw + w * cos_xw;

        let (cos_yz, sin_yz) = (self.angle_yz.cos(), self.angle_yz.sin());
        let y1 = y * cos_yz - z * sin_yz;
        let z1 = y * sin_yz + z * cos_yz;

        let (cos_xy, sin_xy) = (self.angle_xy.cos(), self.angle_xy.sin());
        let x2 = x1 * cos_xy - y1 * sin_xy;
        let y2 = x1 * sin_xy + y1 * cos_xy;
        [x2, y2, z1, w1]
    }
}

impl ScreensaverMode for GeometryMode {
    fn target_fps(&self) -> u32 {
        40
    }

    fn update(&mut self, dt: f64, _metrics: Option<&SystemMetrics>, _media: Option<&MediaInfo>) {
        self.base.update_base(dt);
        if self.fade_in < 1.0 {
            self.fade_in = (self.fade_in + dt * 1.5).min(1.0);
        }
        let rot = self.base.config.geometry_rotation_speed;
        self.angle_xw += dt * rot * 0.75;
        self.angle_yz += dt * rot * 0.55;
        self.angle_xy += dt * rot * 0.35;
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
        let (w, h) = (width as f64, height as f64);
        let cx = w * 0.5 + self.base.burn_x + self.base.jitter_x;
        let cy = h * 0.5 + self.base.burn_y + self.base.jitter_y;

        let base_scale = w.min(h) * 0.28;
        let d4 = 2.4;
        let d3 = 3.2;

        let mut projected = Vec::with_capacity(16);
        for &v in &self.vertices_4d {
            let [x, y, z, w4] = self.rotate_4d(v);
            let wf = 1.0 / (d4 - w4);
            let x3 = x * wf;
            let y3 = y * wf;
            let z3 = z * wf;
            let zf = 1.0 / (d3 - z3);
            let px = cx + x3 * zf * base_scale * 3.5;
            let py = cy + y3 * zf * base_scale * 3.5;
            let depth = (w4 + 1.0) * 0.25 + (z + 1.0) * 0.25;
            projected.push((px, py, depth));
        }

        let mut sorted_edges: Vec<(f64, usize, usize)> = self
            .edges
            .iter()
            .map(|&(i, j)| ((projected[i].2 + projected[j].2) * 0.5, i, j))
            .collect();
        sorted_edges.sort_by(|a, b| a.0.total_cmp(&b.0));

        let line_w_base = self.base.config.geometry_line_width;
        for (depth, i, j) in sorted_edges {
            let p1 = projected[i];
            let p2 = projected[j];
            let edge_alpha = (0.25 + 0.75 * depth) * fade;
            let edge_width = line_w_base * (0.65 + 0.95 * depth);

            let pat = LinearGradient::new(p1.0, p1.1, p2.0, p2.1);
            let c1 = self.base.oled_color(with_alpha(self.base.theme.primary, edge_alpha), 1.0);
            let c2 = self.base.oled_color(with_alpha(self.base.theme.accent, edge_alpha), 1.0);
            pat.add_color_stop_rgba(0.0, c1[0], c1[1], c1[2], c1[3]);
            pat.add_color_stop_rgba(1.0, c2[0], c2[1], c2[2], c2[3]);

            if depth > 0.60 && self.base.config.geometry_glow {
                let gc = self.base.oled_color(with_alpha(self.base.theme.accent, edge_alpha * 0.25), 1.0);
                cr.set_source_rgba(gc[0], gc[1], gc[2], gc[3]);
                cr.set_line_width(edge_width * 2.8);
                cr.move_to(p1.0, p1.1);
                cr.line_to(p2.0, p2.1);
                let _ = cr.stroke();
            }

            let _ = cr.set_source(&pat);
            cr.set_line_width(edge_width);
            cr.move_to(p1.0, p1.1);
            cr.line_to(p2.0, p2.1);
            let _ = cr.stroke();
        }

        for &(px, py, depth) in &projected {
            let node_r = 2.5 + 3.0 * depth;
            let node_alpha = (0.35 + 0.65 * depth) * fade;
            let hc = self.base.oled_color(with_alpha(self.base.theme.bright_foreground, node_alpha * 0.35), 1.0);
            cr.set_source_rgba(hc[0], hc[1], hc[2], hc[3]);
            cr.arc(px, py, node_r * 2.0, 0.0, PI * 2.0);
            let _ = cr.fill();

            let cc = self.base.oled_color(with_alpha(self.base.theme.foreground, node_alpha * 0.95), 1.0);
            cr.set_source_rgba(cc[0], cc[1], cc[2], cc[3]);
            cr.arc(px, py, node_r, 0.0, PI * 2.0);
            let _ = cr.fill();
        }
    }
}
