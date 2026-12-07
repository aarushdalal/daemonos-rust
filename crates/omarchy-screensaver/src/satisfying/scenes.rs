use std::f64::consts::TAU;

pub fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

pub fn harmonograph(n: usize, seed: u64, ratio: f64, damping: f64) -> Vec<[f64; 2]> {
    let mut out = Vec::with_capacity(n);
    let denom = (n - 1).max(1) as f64;
    for i in 0..n {
        let t = 16.0 * (i as f64) / denom;
        let a = TAU * t;
        let b = a * (-ratio - 0.125) + seed as f64 * 0.17;
        let env = (-damping * t).exp();
        out.push([
            (0.47 * a.cos() + 0.22 * b.cos()) * env,
            (0.47 * a.sin() + 0.22 * b.sin()) * env,
        ]);
    }
    out
}

pub struct Geometry {
    pub data: Vec<f32>, // interleaved x, y, z, r, g, b
}

impl Geometry {
    pub fn new() -> Self {
        Self { data: Vec::new() }
    }

    pub fn add_tri(&mut self, v0: [f64; 3], v1: [f64; 3], v2: [f64; 3], col: [f64; 3]) {
        for v in [v0, v1, v2] {
            self.data.push(v[0] as f32);
            self.data.push(v[1] as f32);
            self.data.push(v[2] as f32);
            self.data.push(col[0] as f32);
            self.data.push(col[1] as f32);
            self.data.push(col[2] as f32);
        }
    }

    pub fn line(&mut self, points: &[[f64; 2]], color: [f64; 3], width: f64) {
        if points.len() < 2 {
            return;
        }
        self.data.reserve((points.len() - 1) * 36);
        for w in points.windows(2) {
            let a = w[0];
            let b = w[1];
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let len = (dx * dx + dy * dy).sqrt().max(1e-9);
            let scale = width * 0.0012 / len;
            let nx = -dy * scale;
            let ny = dx * scale;
            let ap = [a[0] + nx, a[1] + ny, 0.0];
            let am = [a[0] - nx, a[1] - ny, 0.0];
            let bp = [b[0] + nx, b[1] + ny, 0.0];
            let bm = [b[0] - nx, b[1] - ny, 0.0];
            self.add_tri(ap, am, bp, color);
            self.add_tri(bp, am, bm, color);
        }
    }

    pub fn line3(&mut self, points: &[[f64; 3]], color: [f64; 3], width: f64) {
        if points.len() < 2 {
            return;
        }
        self.data.reserve((points.len() - 1) * 36);
        for w in points.windows(2) {
            let a = w[0];
            let b = w[1];
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let len = (dx * dx + dy * dy).sqrt().max(1e-9);
            let scale = width * 0.0012 / len;
            let nx = -dy * scale;
            let ny = dx * scale;
            let ap = [a[0] + nx, a[1] + ny, a[2]];
            let am = [a[0] - nx, a[1] - ny, a[2]];
            let bp = [b[0] + nx, b[1] + ny, b[2]];
            let bm = [b[0] - nx, b[1] - ny, b[2]];
            self.add_tri(ap, am, bp, color);
            self.add_tri(bp, am, bm, color);
        }
    }

    pub fn circle(&mut self, x: f64, y: f64, r: f64, color: [f64; 3], width: f64, n: usize) {
        let mut pts = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let a = TAU * i as f64 / n as f64;
            pts.push([x + r * a.cos(), y + r * a.sin()]);
        }
        self.line(&pts, color, width);
    }

    pub fn disk(&mut self, x: f64, y: f64, r: f64, color: [f64; 3], n: usize, z: f64) {
        let c = [x, y, z];
        for i in 0..n {
            let a0 = TAU * i as f64 / n as f64;
            let a1 = TAU * (i + 1) as f64 / n as f64;
            let p0 = [x + r * a0.cos(), y + r * a0.sin(), z];
            let p1 = [x + r * a1.cos(), y + r * a1.sin(), z];
            self.add_tri(c, p0, p1, color);
        }
    }

    pub fn vertex_count(&self) -> i32 {
        (self.data.len() / 6) as i32
    }
}

pub struct InkFilaments {
    pub seed: u64,
    pub accent: [f64; 3],
    pub secondary: [f64; 3],
    pub choreography: bool,
    n: usize,
    length: usize,
    angles: Vec<f64>,
    points: Vec<Vec<[f64; 2]>>,
    pub valid: usize,
    emit: f64,
    pub last_cycle: i64,
}

impl InkFilaments {
    pub fn new(seed: u64, density: usize, choreography: bool, accent: [f64; 3], secondary: [f64; 3]) -> Self {
        let clamped = density.clamp(2, 6);
        let n = clamped * 5;
        let length = 220;
        let groups = n / 5;
        let mut angles = Vec::with_capacity(n);
        for g in 0..groups {
            let base = g as f64 * TAU / groups as f64;
            for k in 0..5 {
                let off = -0.025 + 0.05 * (k as f64 / 4.0);
                angles.push(base + off);
            }
        }
        Self {
            seed,
            accent,
            secondary,
            choreography,
            n,
            length,
            angles,
            points: vec![vec![[0.0, 0.0]; length]; n],
            valid: 0,
            emit: 0.0,
            last_cycle: 0,
        }
    }

    fn sources(&self, time: f64, converge: f64) -> Vec<[f64; 2]> {
        if self.choreography {
            let mut out = Vec::with_capacity(self.n);
            for i in 0..self.n {
                let group = i / 5;
                let side = if group % 2 == 1 { -1.0 } else { 1.0 };
                let k = i % 5;
                let off = -0.004 + 0.008 * (k as f64 / 4.0);
                let radius = 0.22 + 0.02 * (group / 2) as f64 + off;
                out.push([side * radius, -0.20 + 0.04 * (time * 0.25).sin()]);
            }
            return out;
        }
        let mut out = Vec::with_capacity(self.n);
        for (i, &ang) in self.angles.iter().enumerate() {
            let a = ang + (time * 0.07).sin() * 0.3 + self.seed as f64 * 0.31;
            let k = i % 5;
            let off = -0.006 + 0.012 * (k as f64 / 4.0);
            let r = 0.27 - 0.16 * converge + off;
            out.push([a.cos() * r, a.sin() * r]);
        }
        out
    }

    pub fn update(&mut self, time: f64, dt: f64, vortex: f64) {
        let cyc = (time / 120.0) as i64;
        if cyc != self.last_cycle {
            self.valid = 0;
            self.last_cycle = cyc;
        }
        let phase = (time % 120.0) / 120.0;
        let converge = smooth((phase - 0.4) / 0.25) * (1.0 - smooth((phase - 0.76) / 0.16));

        if self.choreography {
            let align = smooth((phase - 0.16) / 0.48);
            for strand in &mut self.points {
                for p in strand.iter_mut() {
                    let sgn = if p[0] > 0.0 { 1.0 } else if p[0] < 0.0 { -1.0 } else { 0.0 };
                    let mut vx = (-p[1] * sgn) * (0.22 + vortex * 0.12);
                    let mut vy = p[0].abs() * (0.22 + vortex * 0.12);
                    vx += (p[1] * 7.0 + time * 0.35 + self.seed as f64).sin() * 0.055 * (1.0 - align);
                    vy += (p[0] * 6.0 - time * 0.28).cos() * 0.055 * (1.0 - align);
                    vx -= p[0] * 0.12;
                    vy -= p[1] * 0.12;
                    p[0] += vx * dt;
                    p[1] += vy * dt;
                }
            }
        } else {
            for strand in &mut self.points {
                for p in strand.iter_mut() {
                    let r = (p[0] * p[0] + p[1] * p[1]).sqrt();
                    let factor = (0.14 + vortex * 0.18) / (r + 0.18);
                    let mut vx = -p[1] * factor;
                    let mut vy = p[0] * factor;
                    vx += (p[1] * 7.0 + time * 0.35).sin() * 0.065;
                    vy += (p[0] * 6.0 - time * 0.28).cos() * 0.065;
                    vx -= p[0] * converge * 0.26;
                    vy -= p[1] * converge * 0.26;
                    p[0] += vx * dt;
                    p[1] += vy * dt;
                }
            }
        }

        self.emit += dt;
        if self.emit >= 0.08 {
            self.emit %= 0.08;
            let srcs = self.sources(time, converge);
            for (i, strand) in self.points.iter_mut().enumerate() {
                strand.copy_within(0..self.length - 1, 1);
                strand[0] = srcs[i];
            }
            self.valid = self.length.min(self.valid + 1);
        }
    }

    pub fn geometry(&self, time: f64, intensity: f64) -> Geometry {
        let mut g = Geometry::new();
        if self.valid < 2 {
            return g;
        }
        let phase = (time % 120.0) / 120.0;
        let fade = smooth(time / 1.0) * (1.0 - smooth((phase - 0.79) / 0.19));
        for (i, strand) in self.points.iter().enumerate() {
            let base = if i % 2 == 0 { self.accent } else { self.secondary };
            let mult = (1.15 + 0.35 * (i as f64 * 2.1).sin().powi(2)) * intensity * fade;
            let col = [base[0] * mult, base[1] * mult, base[2] * mult];
            let scaled: Vec<[f64; 2]> = strand[..self.valid]
                .iter()
                .map(|p| [p[0] * 2.0, p[1] * 2.0])
                .collect();
            g.line(&scaled, col, 1.6);
        }
        g
    }
}
