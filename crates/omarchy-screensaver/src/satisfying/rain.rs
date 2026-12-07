use crate::satisfying::scenes::Geometry;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

pub struct Rain {
    rng: StdRng,
    pub params: Map<String, Value>,
    pub accent: [f64; 3],
    pub secondary: [f64; 3],
    drops: Vec<[f64; 4]>,  // x, y, r, v
    trails: Vec<[f64; 5]>, // x, a, b, r, age
    clock: f64,
}

impl Rain {
    pub fn new(seed: u64, params: Map<String, Value>, accent: [f64; 3], secondary: [f64; 3]) -> Self {
        let mut rng = StdRng::seed_from_u64(seed);
        let mut drops = Vec::with_capacity(36);
        let mut trails = Vec::with_capacity(36);
        for _ in 0..36 {
            let x = rng.gen_range(-1.0..1.0);
            let y = rng.gen_range(-0.7..0.9);
            let r = rng.gen_range(0.010..0.024);
            let v = rng.gen_range(0.04..0.16);
            drops.push([x, y, r, v]);
            trails.push([x, y + v * 0.65, y, r * 0.45, rng.gen_range(0.2..2.5)]);
        }
        Self {
            rng,
            params,
            accent,
            secondary,
            drops,
            trails,
            clock: 0.0,
        }
    }

    pub fn update_theme(&mut self, accent: [f64; 3], secondary: [f64; 3]) {
        self.accent = accent;
        self.secondary = secondary;
    }

    pub fn update(&mut self, dt: f64) {
        let intensity = self
            .params
            .get("rain_intensity")
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0);
        let friction = self
            .params
            .get("surface_friction")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.5);

        self.clock += dt;
        let interval = 0.16 / intensity;
        while self.clock > interval {
            self.clock -= interval;
            if self.drops.len() < 180 {
                self.drops.push([
                    self.rng.gen_range(-1.0..1.0),
                    self.rng.gen_range(-0.1..0.9),
                    self.rng.gen_range(0.010..0.024),
                    0.0,
                ]);
            }
        }

        for drop in &mut self.drops {
            let accel = (drop[2] - 0.008 * friction).max(0.0) * 2.2;
            drop[3] = (drop[3] + accel * dt).min(0.28);
            let old_y = drop[1];
            drop[1] -= drop[3] * dt;
            if drop[3] > 0.012 {
                self.trails.push([drop[0], old_y, drop[1], drop[2] * 0.45, 0.0]);
            }
        }

        let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let mut removed = HashSet::new();
        for i in 0..self.drops.len() {
            if removed.contains(&i) {
                continue;
            }
            let (mut x, mut y, mut r, v) = (
                self.drops[i][0],
                self.drops[i][1],
                self.drops[i][2],
                self.drops[i][3],
            );
            let cell = ((x / 0.06).floor() as i32, (y / 0.06).floor() as i32);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(indices) = grid.get(&(cell.0 + dx, cell.1 + dy)) {
                        for &j in indices {
                            if removed.contains(&j) {
                                continue;
                            }
                            let other = self.drops[j];
                            let dist = (x - other[0]).hypot(y - other[1]);
                            if dist < r + other[2] {
                                let area = r * r + other[2] * other[2];
                                x = (x * r * r + other[0] * other[2] * other[2]) / area;
                                y = (y * r * r + other[1] * other[2] * other[2]) / area;
                                r = area.sqrt();
                                self.drops[i] = [x, y, r, v.max(other[3])];
                                removed.insert(j);
                            }
                        }
                    }
                }
            }
            grid.entry(cell).or_default().push(i);
        }

        let mut kept = Vec::with_capacity(self.drops.len());
        for (i, &d) in self.drops.iter().enumerate() {
            if !removed.contains(&i) && d[1] > -0.95 {
                kept.push(d);
            }
        }
        self.drops = kept;

        for tr in &mut self.trails {
            tr[4] += dt;
        }
        self.trails.retain(|v| v[4] < 8.0);
        if self.trails.len() > 1200 {
            let drain = self.trails.len() - 1200;
            self.trails.drain(0..drain);
        }
    }

    pub fn geometry(&self, time: f64) -> Geometry {
        let mut g = Geometry::new();
        let fade = (time / 1.0).min(1.0);
        let acc = self.accent;
        let sec = self.secondary;

        for &[x, a, b, r, age] in &self.trails {
            let mult = 1.15 * (-age * 0.40).exp() * fade;
            g.line(&[[x, a], [x, b]], [acc[0] * mult, acc[1] * mult, acc[2] * mult], (r * 190.0).max(1.1));
        }
        for &[x, y, r, v] in &self.drops {
            g.disk(x, y, r, [acc[0] * 0.55 * fade, acc[1] * 0.55 * fade, acc[2] * 0.55 * fade], 40, 0.0);
            let mut spec_pts = Vec::with_capacity(16);
            for i in 0..16 {
                let a = 0.25 + (2.4 - 0.25) * (i as f64 / 15.0);
                spec_pts.push([x + r * 0.72 * a.cos(), y + r * (1.0 + v * 1.5) * a.sin()]);
            }
            g.line(&spec_pts, [sec[0] * 1.7 * fade, sec[1] * 1.7 * fade, sec[2] * 1.7 * fade], 1.35);
            g.circle(x, y, r, [sec[0] * 1.2 * fade, sec[1] * 1.2 * fade, sec[2] * 1.2 * fade], 1.3, 24);
        }
        g
    }
}
