use crate::satisfying::machine3d::{box_mesh, cylinder, gear, ring, Mesh};
use crate::satisfying::scenes::smooth;
use crate::satisfying::world::{mat_mul, mat_vec, rotation_x, rotation_y, rotation_z, World};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::{Map, Value};
use std::f64::consts::{PI, TAU};

fn get_f(p: &Map<String, Value>, k: &str, d: f64) -> f64 {
    p.get(k).and_then(|v| v.as_f64()).unwrap_or(d)
}

fn get_u(p: &Map<String, Value>, k: &str, d: usize) -> usize {
    p.get(k).and_then(|v| v.as_u64()).map(|x| x as usize).unwrap_or(d)
}

fn sphere(r: f64, color: [f64; 3], n: usize, m: usize) -> Mesh {
    let mut grid = vec![vec![[0.0; 3]; m + 1]; n + 1];
    for (i, col) in grid.iter_mut().enumerate() {
        let a = TAU * i as f64 / n as f64;
        for (j, slot) in col.iter_mut().enumerate() {
            let b = -PI * 0.5 + PI * j as f64 / m as f64;
            *slot = [r * b.cos() * a.cos(), r * b.sin(), r * b.cos() * a.sin()];
        }
    }
    let mut faces = Vec::with_capacity(n * m * 2);
    for i in 0..n {
        for j in 0..m {
            faces.push([grid[i][j], grid[i + 1][j], grid[i][j + 1]]);
            faces.push([grid[i][j + 1], grid[i + 1][j], grid[i + 1][j + 1]]);
        }
    }
    let colors = vec![color; faces.len()];
    Mesh { faces, colors }
}

fn gradient_central(pts: &[[f64; 3]]) -> Vec<[f64; 3]> {
    let n = pts.len();
    let mut out = vec![[0.0; 3]; n];
    if n < 2 {
        return out;
    }
    for i in 0..n {
        let prev = pts[i.saturating_sub(1)];
        let next = pts[(i + 1).min(n - 1)];
        let d = if i == 0 || i == n - 1 { 1.0 } else { 2.0 };
        out[i] = [
            (next[0] - prev[0]) / d,
            (next[1] - prev[1]) / d,
            (next[2] - prev[2]) / d,
        ];
    }
    out
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm3(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
    [v[0] / l, v[1] / l, v[2] / l]
}

fn tube(path: &[[f64; 3]], r: f64, color: [f64; 3]) -> Mesh {
    let tang = gradient_central(path);
    let mut rings = Vec::with_capacity(path.len());
    for (i, &pt) in path.iter().enumerate() {
        let side = norm3(cross(tang[i], [0.0, 1.0, 0.0]));
        let up = norm3(cross(side, tang[i]));
        let mut ring_pts = [[0.0; 3]; 8];
        for (k, slot) in ring_pts.iter_mut().enumerate() {
            let a = k as f64 * TAU / 8.0;
            let (ca, sa) = (a.cos(), a.sin());
            *slot = [
                pt[0] + r * (side[0] * ca + up[0] * sa),
                pt[1] + r * (side[1] * ca + up[1] * sa),
                pt[2] + r * (side[2] * ca + up[2] * sa),
            ];
        }
        rings.push(ring_pts);
    }
    let mut faces = Vec::with_capacity((path.len().saturating_sub(1)) * 16);
    for i in 0..path.len().saturating_sub(1) {
        for k in 0..8 {
            let j = (k + 1) % 8;
            faces.push([rings[i][k], rings[i + 1][k], rings[i][j]]);
            faces.push([rings[i][j], rings[i + 1][k], rings[i + 1][j]]);
        }
    }
    let colors = vec![color; faces.len()];
    Mesh { faces, colors }
}

pub struct Physical {
    pub key: String,
    pub seed: u64,
    pub params: Map<String, Value>,
    cycle: i64,

    target: Vec<[f64; 3]>,
    initial: Vec<[f64; 3]>,
    block: Option<Mesh>,

    path: Vec<[f64; 3]>,
    rails: Vec<Mesh>,
    travel: Vec<f64>,
    ball: Option<Mesh>,

    positions: Vec<[f64; 3]>,
    dist: Vec<f64>,
    yaw: Vec<f64>,
    domino: Option<Mesh>,

    sun: Option<Mesh>,
    planet: Option<Mesh>,

    pins: Vec<[f64; 3]>,
    pin: Option<Mesh>,

    rings: Vec<Mesh>,
}

impl Physical {
    pub fn new(key: &str, seed: u64, params: Map<String, Value>) -> Self {
        let mut p = Self {
            key: key.to_string(),
            seed,
            params,
            cycle: -1,
            target: Vec::new(),
            initial: Vec::new(),
            block: None,
            path: Vec::new(),
            rails: Vec::new(),
            travel: Vec::new(),
            ball: None,
            positions: Vec::new(),
            dist: Vec::new(),
            yaw: Vec::new(),
            domino: None,
            sun: None,
            planet: None,
            pins: Vec::new(),
            pin: None,
            rings: Vec::new(),
        };
        p.build(seed);
        p
    }

    pub fn build(&mut self, seed: u64) {
        self.seed = seed;
        let mut rng = StdRng::seed_from_u64(seed);
        match self.key.as_str() {
            "monolithic_construction" => {
                self.target.clear();
                self.initial.clear();
                for y in 0..10 {
                    for x in -8_i32..9 {
                        let xf = x as f64;
                        let yf = y as f64;
                        let radius = (xf / 6.0).powi(2) + ((yf - 3.0) / 6.0).powi(2);
                        if (y < 4 && (4..=6).contains(&x.abs())) || (y >= 3 && radius > 0.62 && radius < 1.15) {
                            self.target.push([xf * 0.082, yf * 0.082 - 0.35, 0.0]);
                            self.initial.push([
                                rng.gen_range(-1.0..1.0),
                                rng.gen_range(-0.1..0.65),
                                rng.gen_range(-0.65..0.65),
                            ]);
                        }
                    }
                }
                let bs = get_f(&self.params, "block_scale", 1.0);
                self.block = Some(box_mesh(0.078 * bs, 0.078 * bs, 0.13 * bs, [0.24, 0.27, 0.31]));
            }
            "infinite_marble_machine" => {
                let route = get_u(&self.params, "route", (seed % 3) as usize);
                self.path = (0..=1000)
                    .map(|i| {
                        let a = TAU * i as f64 / 1000.0;
                        if route == 0 {
                            [0.73 * a.cos(), 0.12 * (2.0 * a).sin(), 0.42 * a.sin()]
                        } else if route == 2 {
                            [
                                (0.58 + 0.12 * (3.0 * a).cos()) * a.cos(),
                                0.16 * (3.0 * a).sin(),
                                (0.36 + 0.07 * (3.0 * a).cos()) * a.sin(),
                            ]
                        } else {
                            [
                                0.73 * a.sin(),
                                0.16 * a.cos() + 0.10 * (2.0 * a).cos(),
                                (0.34 + 0.035 * route as f64) * (2.0 * a).sin(),
                            ]
                        }
                    })
                    .collect();
                let tang = gradient_central(&self.path);
                let mut left_rail = Vec::with_capacity(self.path.len());
                let mut right_rail = Vec::with_capacity(self.path.len());
                for (i, &pt) in self.path.iter().enumerate() {
                    let s = norm3(cross(tang[i], [0.0, 1.0, 0.0]));
                    left_rail.push([pt[0] - s[0] * 0.026, pt[1] - s[1] * 0.026, pt[2] - s[2] * 0.026]);
                    right_rail.push([pt[0] + s[0] * 0.026, pt[1] + s[1] * 0.026, pt[2] + s[2] * 0.026]);
                }
                self.rails = vec![
                    tube(&left_rail, 0.008, [0.29, 0.32, 0.36]),
                    tube(&right_rail, 0.008, [0.29, 0.32, 0.36]),
                ];
                self.travel.clear();
                self.travel.push(0.0);
                let mut cum = 0.0;
                for w in self.path.windows(2) {
                    let ds = ((w[1][0] - w[0][0]).powi(2)
                        + (w[1][1] - w[0][1]).powi(2)
                        + (w[1][2] - w[0][2]).powi(2))
                    .sqrt();
                    let vel = (1.2 - 1.4 * w[0][1]).max(0.12).sqrt();
                    cum += ds / vel;
                    self.travel.push(cum);
                }
                self.ball = Some(sphere(0.029, [0.43, 0.47, 0.52], 18, 10));
            }
            "domino_architect" => {
                let branches = get_u(&self.params, "branch_count", 6);
                self.positions.clear();
                self.dist.clear();
                self.yaw.clear();
                for k in 0..branches {
                    let a = k as f64 * TAU / branches as f64;
                    let mut b_path = Vec::with_capacity(27);
                    for i in 0..27 {
                        let u = 0.04 + (0.67 - 0.04) * (i as f64 / 26.0);
                        let theta = a + 0.36 * (u * PI / 0.67).sin();
                        b_path.push([u * theta.cos(), 0.0, u * theta.sin()]);
                    }
                    let tang = gradient_central(&b_path);
                    let mut cum_d = 0.04;
                    for i in 0..b_path.len() {
                        if i > 0 {
                            cum_d += ((b_path[i][0] - b_path[i - 1][0]).powi(2)
                                + (b_path[i][2] - b_path[i - 1][2]).powi(2))
                            .sqrt();
                        }
                        self.positions.push(b_path[i]);
                        self.dist.push(cum_d);
                        self.yaw.push(tang[i][0].atan2(tang[i][2]));
                    }
                }
                self.domino = Some(box_mesh(0.021, 0.085, 0.014, [0.29, 0.32, 0.36]));
            }
            "mechanical_eternity" => {
                self.sun = Some(gear(72, 0.008, 0.035));
                self.planet = Some(gear(24, 0.008, 0.025));
            }
            "wave_field" => {
                let n = get_u(&self.params, "pin_density", 36);
                self.pins.clear();
                for iz in 0..n {
                    let z = -0.45 + 0.90 * (iz as f64 / (n - 1).max(1) as f64);
                    for ix in 0..n {
                        let x = -0.65 + 1.30 * (ix as f64 / (n - 1).max(1) as f64);
                        self.pins.push([x, 0.0, z]);
                    }
                }
                self.pin = Some(box_mesh(1.0, 1.0, 1.0, [0.30, 0.33, 0.37]));
            }
            "orbital_synchronization" => {
                let rc = get_u(&self.params, "ring_count", 10);
                self.rings = (0..rc)
                    .map(|i| ring(0.15 + i as f64 * 0.047, 0.141 + i as f64 * 0.047, 0.013, [0.31, 0.34, 0.38], 96))
                    .collect();
            }
            _ => {}
        }
    }

    pub fn world(&mut self, mut time: f64) -> World {
        let speed_mul = self
            .params
            .get("rotation_speed")
            .or_else(|| self.params.get("marble_speed"))
            .or_else(|| self.params.get("fold_speed"))
            .or_else(|| self.params.get("assembly_speed"))
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0);
        time *= speed_mul;
        let cyc = (time / 90.0) as i64;
        let t = time % 90.0;
        if cyc != self.cycle {
            if self.cycle >= 0 {
                self.build(self.seed + 1);
            }
            self.cycle = cyc;
        }
        let mut w = World::new();

        match self.key.as_str() {
            "silk_continuum" => {
                let phase = smooth((t + 10.0) / 38.0) * (1.0 - smooth((t - 72.0) / 16.0));
                let coils = 3.0 - 2.0 * phase;
                let rc = get_u(&self.params, "ribbon_count", 2);
                let stiff = get_f(&self.params, "stiffness", 0.6);
                let rwidth = get_f(&self.params, "ribbon_width", 0.045) * 1.35;
                let npts = 260usize;
                for k in 0..rc {
                    let mut center = Vec::with_capacity(npts);
                    let mut u_vals = Vec::with_capacity(npts);
                    let mut a_vals = Vec::with_capacity(npts);
                    for i in 0..npts {
                        let u = (TAU * 0.94) * (i as f64 / (npts - 1) as f64);
                        let a = u * coils + time * 0.24;
                        center.push([0.46 * a.cos(), 0.40 * a.sin(), 0.08 * u * coils - 0.42 + k as f64 * 0.18]);
                        u_vals.push(u);
                        a_vals.push(a);
                    }
                    let tang = gradient_central(&center);
                    let mut left = Vec::with_capacity(npts);
                    let mut right = Vec::with_capacity(npts);
                    for i in 0..npts {
                        let f = u_vals[i] * (0.3 + 0.4 * (1.0 - stiff)) + time * 0.12;
                        let side_raw = [a_vals[i].cos() * f.cos(), a_vals[i].sin() * f.cos(), f.sin()];
                        let tg = tang[i];
                        let t2 = (tg[0] * tg[0] + tg[1] * tg[1] + tg[2] * tg[2]).max(1e-9);
                        let dot_st = side_raw[0] * tg[0] + side_raw[1] * tg[1] + side_raw[2] * tg[2];
                        let side = norm3([
                            side_raw[0] - tg[0] * (dot_st / t2),
                            side_raw[1] - tg[1] * (dot_st / t2),
                            side_raw[2] - tg[2] * (dot_st / t2),
                        ]);
                        left.push([center[i][0] - side[0] * rwidth, center[i][1] - side[1] * rwidth, center[i][2] - side[2] * rwidth]);
                        right.push([center[i][0] + side[0] * rwidth, center[i][1] + side[1] * rwidth, center[i][2] + side[2] * rwidth]);
                    }
                    let mut faces = Vec::with_capacity((npts - 1) * 2);
                    for i in 0..(npts - 1) {
                        faces.push([left[i], right[i], left[i + 1]]);
                        faces.push([left[i + 1], right[i], right[i + 1]]);
                    }
                    let mesh = Mesh { colors: vec![[0.45, 0.49, 0.55]; faces.len()], faces };
                    w.add(&mesh, [0.0, 0.0, 0.0], None, None);
                }
            }
            "mechanical_eternity" => {
                let angle = time * 0.36;
                let finish_mult = 0.65 + 0.35 * get_f(&self.params, "finish", 0.7);
                if let Some(ref sun) = self.sun {
                    w.add(sun, [0.0, 0.0, 0.0], Some(rotation_z(angle)), None);
                }
                let post = cylinder(0.013, 0.10, [0.34, 0.38, 0.43], 16);
                for k in 0..10 {
                    let theta = k as f64 * TAU / 10.0;
                    let pos = [0.384 * theta.cos(), 0.384 * theta.sin(), 0.0];
                    let a = theta + PI - (PI - 72.0 * (theta - angle)) / 24.0;
                    if let Some(ref planet) = self.planet {
                        w.add(planet, pos, Some(rotation_z(a)), None);
                    }
                    w.add(&post, pos, None, None);
                }
                w.add(&ring(0.505, 0.493, 0.025, [0.26, 0.30, 0.35], 120), [0.0, 0.0, -0.05], None, None);
                w.add(&ring(0.10, 0.094, 0.015, [0.46, 0.50, 0.56], 48), [0.0, -0.66, 0.0], Some(rotation_y((angle * 2.2).sin() * 0.65)), None);
                for c in w.data.chunks_exact_mut(9) {
                    c[6] *= finish_mult as f32;
                    c[7] *= finish_mult as f32;
                    c[8] *= finish_mult as f32;
                }
            }
            "infinite_marble_machine" => {
                for rail in &self.rails {
                    w.add(rail, [0.0, 0.0, 0.0], None, None);
                }
                let max_tr = *self.travel.last().unwrap_or(&1.0);
                let tr = (time * 0.42) % max_tr;
                let idx = self.travel.partition_point(|&v| v < tr).saturating_sub(1).min(self.path.len().saturating_sub(2));
                let span = (self.travel[idx + 1] - self.travel[idx]).max(1e-9);
                let u = (tr - self.travel[idx]) / span;
                let mut pos = [
                    self.path[idx][0] * (1.0 - u) + self.path[idx + 1][0] * u,
                    self.path[idx][1] * (1.0 - u) + self.path[idx + 1][1] * u + 0.025,
                    self.path[idx][2] * (1.0 - u) + self.path[idx + 1][2] * u,
                ];
                let _ = &mut pos;
                if let Some(ref ball) = self.ball {
                    w.add(ball, pos, None, None);
                }
                let post = cylinder(0.014, 0.30, [0.25, 0.28, 0.33], 16);
                let gate = ring(0.082, 0.074, 0.014, [0.38, 0.42, 0.48], 48);
                for at_idx in [80usize, 300, 550, 800] {
                    if let Some(&at) = self.path.get(at_idx) {
                        w.add(&post, [at[0], at[1] - 0.16, at[2]], Some(rotation_x(PI * 0.5)), None);
                        let d2 = (pos[0] - at[0]).powi(2) + (pos[1] - at[1]).powi(2) + (pos[2] - at[2]).powi(2);
                        let prox = (-d2 / 0.025).exp();
                        w.add(&gate, at, Some(rotation_x(PI * 0.5 + prox * 0.85)), None);
                    }
                }
            }
            "domino_architect" => {
                let fall_sp = get_f(&self.params, "fall_speed", 0.5);
                if let Some(ref dom) = self.domino {
                    for i in 0..self.positions.len() {
                        let assembled = smooth((t + 2.5 - i as f64 * 0.03) / 1.2);
                        let fall = smooth((t - (2.2 + self.dist[i] * 4.5)) / fall_sp) * PI * 0.5;
                        let rot = mat_mul(rotation_y(self.yaw[i]), rotation_x(fall));
                        let off = mat_vec(rot, [0.0, 0.0425, 0.0]);
                        let center = [
                            self.positions[i][0] + off[0],
                            self.positions[i][1] + off[1] + 0.45 * (1.0 - assembled),
                            self.positions[i][2] + off[2],
                        ];
                        w.add(dom, center, Some(rot), None);
                    }
                }
            }
            "wave_field" => {
                if let Some(ref pin) = self.pin {
                    let env = smooth((t + 12.0) / 18.0) * (1.0 - smooth((t - 75.0) / 14.0));
                    let amp = get_f(&self.params, "wave_amplitude", 0.13) * 1.25;
                    let wl = get_f(&self.params, "wavelength", 1.0);
                    let mut inst = Vec::with_capacity(self.pins.len());
                    for &q in &self.pins {
                        let height = 0.18
                            + amp * env * ((q[0] * 8.0 / wl - time * 1.35).sin() + 0.50 * (q[2] * 11.0 / wl - time * 1.05).sin());
                        inst.push(([0.013, height, 0.013], [q[0], q[1] + height * 0.5 - 0.20, q[2]], [0.0; 3]));
                    }
                    w.add_transformed_faces(pin, &inst, [0.42, 0.46, 0.52]);
                }
            }
            "orbital_synchronization" => {
                let period = 42.0;
                let a = TAU * (time % period) / period;
                for (i, mesh) in self.rings.iter().enumerate() {
                    let rot = mat_mul(rotation_y(a * (i as f64 + 1.0)), rotation_x(a * (i as f64 + 2.0)));
                    w.add(mesh, [0.0, 0.0, 0.0], Some(rot), None);
                }
            }
            "infinite_origami" => {
                let panels = get_u(&self.params, "fold_count", 10);
                let u = 0.18 + 0.82 * (0.5 - 0.5 * (time * 0.48).cos());
                let angle = u * 74.0_f64.to_radians();
                let length = 1.42 / panels as f64;
                let mut verts = vec![[0.0, 0.0, 0.0]];
                for i in 0..panels {
                    let last = *verts.last().unwrap();
                    let sgn = if i % 2 == 1 { 1.0 } else { -1.0 };
                    verts.push([last[0] + length * angle.cos(), last[1] + length * angle.sin() * sgn, 0.0]);
                }
                let mean_x = verts.iter().map(|v| v[0]).sum::<f64>() / verts.len() as f64;
                let mean_y = verts.iter().map(|v| v[1]).sum::<f64>() / verts.len() as f64;
                for v in &mut verts {
                    v[0] -= mean_x;
                    v[1] -= mean_y;
                }
                let tilt = mat_mul(rotation_x(0.38 + 0.18 * (time * 0.25).sin()), rotation_y(time * 0.22));
                for i in 0..panels {
                    let a = verts[i];
                    let b = verts[i + 1];
                    let c0 = mat_vec(tilt, [a[0], a[1], -0.46]);
                    let c1 = mat_vec(tilt, [b[0], b[1], -0.46]);
                    let c2 = mat_vec(tilt, [a[0], a[1], 0.46]);
                    let c3 = mat_vec(tilt, [b[0], b[1], 0.46]);
                    let col = if i % 2 == 0 { [0.44, 0.48, 0.54] } else { [0.32, 0.36, 0.42] };
                    let m = Mesh {
                        faces: vec![[c0, c1, c2], [c2, c1, c3]],
                        colors: vec![col, col],
                    };
                    w.add(&m, [0.0, 0.0, 0.0], None, None);
                }
            }
            "monolithic_construction" => {
                if let Some(ref blk) = self.block {
                    for (i, (&target, &start)) in self.target.iter().zip(self.initial.iter()).enumerate() {
                        let u = smooth((t + 5.5 - i as f64 * 0.14) / 4.0);
                        let lift_y = 0.45 * (u * PI).sin();
                        let pos = [
                            start[0] * (1.0 - u) + target[0] * u,
                            start[1] * (1.0 - u) + target[1] * u + lift_y,
                            start[2] * (1.0 - u) + target[2] * u,
                        ];
                        w.add(blk, pos, None, None);
                    }
                }
            }
            _ => {}
        }
        w
    }
}
