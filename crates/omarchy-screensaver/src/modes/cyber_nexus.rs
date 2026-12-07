use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::BaseModeState;
use crate::modes::studio::{halo, AmbientState, TAU};
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::ThemePalette;
use cairo::Context;
use rand::Rng;
use std::collections::{BTreeSet, HashMap};
use std::f64::consts::PI;

struct Packet {
    u: usize,
    v: usize,
    progress: f64,
    speed: f64,
}

pub struct CyberNexusMode {
    base: BaseModeState,
    amb: AmbientState,
    nodes: Vec<(f64, f64)>,
    edges: Vec<(usize, usize)>,
    adjacency: HashMap<usize, Vec<usize>>,
    packets: Vec<Packet>,
}

impl CyberNexusMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        let mut m = Self {
            base: BaseModeState::new(theme, config, monitor_index),
            amb: AmbientState::new(monitor_index),
            nodes: Vec::new(),
            edges: Vec::new(),
            adjacency: HashMap::new(),
            packets: Vec::new(),
        };
        m.build_grid(1920, 1080);
        m
    }

    fn build_grid(&mut self, width: i32, height: i32) {
        self.nodes.clear();
        self.edges.clear();
        self.adjacency.clear();
        self.packets.clear();

        let (w, h) = (width as f64, height as f64);
        let r = (w.min(h) * 0.075).max(32.0);
        let dx = 3.0_f64.sqrt() * r;
        let dy = 1.5 * r;

        let mut vertices: HashMap<(i64, i64), usize> = HashMap::new();
        let mut edge_set: BTreeSet<(usize, usize)> = BTreeSet::new();

        let max_rows = (h / dy) as i32 + 2;
        let max_cols = (w / dx) as i32 + 2;
        for row in -1..max_rows {
            for col in -1..max_cols {
                let cx = col as f64 * dx + (row.rem_euclid(2) as f64) * dx * 0.5;
                let cy = row as f64 * dy;
                let mut ids = [0usize; 6];
                for i in 0..6 {
                    let a = PI / 6.0 + (i as f64) * TAU / 6.0;
                    let px = cx + r * a.cos();
                    let py = cy + r * a.sin();
                    let key = ((px * 1000.0).round() as i64, (py * 1000.0).round() as i64);
                    let id = *vertices.entry(key).or_insert_with(|| {
                        let idx = self.nodes.len();
                        self.nodes.push((key.0 as f64 / 1000.0, key.1 as f64 / 1000.0));
                        self.adjacency.insert(idx, Vec::new());
                        idx
                    });
                    ids[i] = id;
                }
                for i in 0..6 {
                    let a = ids[i];
                    let b = ids[(i + 1) % 6];
                    edge_set.insert(if a <= b { (a, b) } else { (b, a) });
                }
            }
        }
        self.edges = edge_set.into_iter().collect();
        for &(u, v) in &self.edges {
            self.adjacency.entry(u).or_default().push(v);
            self.adjacency.entry(v).or_default().push(u);
        }
        if !self.edges.is_empty() {
            for _ in 0..18 {
                let (u, v) = self.edges[self.amb.rng.gen_range(0..self.edges.len())];
                self.packets.push(Packet {
                    u,
                    v,
                    progress: self.amb.rng.r#gen::<f64>(),
                    speed: self.amb.rng.gen_range(0.25..0.6),
                });
            }
        }
    }
}

impl ScreensaverMode for CyberNexusMode {
    fn target_fps(&self) -> u32 {
        30
    }

    fn on_resize(&mut self, width: i32, height: i32) {
        if width > 0 && height > 0 && (width != self.amb.width || height != self.amb.height) {
            self.amb.width = width;
            self.amb.height = height;
            self.build_grid(width, height);
        }
    }

    fn update(&mut self, dt: f64, _metrics: Option<&SystemMetrics>, _media: Option<&MediaInfo>) {
        self.base.update_base(dt);
        self.amb.update(dt);
        for p in &mut self.packets {
            p.progress += dt.max(0.0) * p.speed;
            if p.progress >= 1.0 {
                let nbs = self.adjacency.get(&p.v);
                let next_v = if let Some(list) = nbs {
                    let filtered: Vec<usize> = list.iter().copied().filter(|&n| n != p.u).collect();
                    if filtered.is_empty() {
                        p.u
                    } else {
                        filtered[self.amb.rng.gen_range(0..filtered.len())]
                    }
                } else {
                    p.u
                };
                p.u = p.v;
                p.v = next_v;
                p.progress %= 1.0;
            }
        }
    }

    fn update_theme(&mut self, theme: &ThemePalette) {
        self.base.update_theme(theme);
    }

    fn update_config(&mut self, config: &Config) {
        self.base.update_config(config);
    }

    fn render(&mut self, cr: &Context, width: i32, height: i32, scale: f64) {
        if width != self.amb.width || height != self.amb.height {
            self.on_resize(width, height);
        }
        self.base.clear_background(cr, width, height);
        let (w, h) = (width as f64, height as f64);
        let (cx, cy) = self.amb.anchor(&self.base, w, h);
        let fade = self.amb.fade(&self.base);
        let _ = cr.save();
        cr.translate(cx - w * 0.5, cy - h * 0.5);

        let color = self.base.theme.accent;
        let bright = self.base.theme.bright_foreground;
        cr.set_line_width(1.25 * scale);
        for &(u, v) in &self.edges {
            let (x1, y1) = self.nodes[u];
            let (x2, y2) = self.nodes[v];
            cr.move_to(x1, y1);
            cr.line_to(x2, y2);
        }
        cr.set_source_rgba(color[0], color[1], color[2], 0.42 * fade);
        let _ = cr.stroke();

        for &(x, y) in &self.nodes {
            cr.new_sub_path();
            cr.arc(x, y, 2.0 * scale, 0.0, TAU);
        }
        let sec = self.base.theme.secondary;
        cr.set_source_rgba(sec[0], sec[1], sec[2], 0.55 * fade);
        let _ = cr.fill();

        for (i, p) in self.packets.iter().enumerate() {
            let (x1, y1) = self.nodes[p.u];
            let (x2, y2) = self.nodes[p.v];
            let x = x1 + (x2 - x1) * p.progress;
            let y = y1 + (y2 - y1) * p.progress;
            let c = if i % 3 != 0 { color } else { sec };
            halo(cr, x, y, 16.0 * scale, c, 0.55 * fade);
            cr.set_source_rgba(c[0], c[1], c[2], 0.88 * fade);
            cr.set_line_width(2.6 * scale);
            let start = (p.progress - 0.45).max(0.0);
            cr.move_to(x1 + (x2 - x1) * start, y1 + (y2 - y1) * start);
            cr.line_to(x, y);
            let _ = cr.stroke();

            cr.new_path();
            cr.arc(x, y, 2.4 * scale, 0.0, TAU);
            cr.set_source_rgba(bright[0], bright[1], bright[2], 0.90 * fade);
            let _ = cr.fill();
        }
        let _ = cr.restore();
    }
}
