use crate::satisfying::routing::{plan_routes, PlannedRoutes};
use crate::satisfying::scenes::{smooth, Geometry};
use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::f64::consts::{PI, TAU};

fn get_f(p: &Map<String, Value>, k: &str, d: f64) -> f64 {
    p.get(k).and_then(|v| v.as_f64()).unwrap_or(d)
}

fn get_u(p: &Map<String, Value>, k: &str, d: usize) -> usize {
    p.get(k).and_then(|v| v.as_u64()).map(|x| x as usize).unwrap_or(d)
}

fn project(points: &[[f64; 3]], angle: f64) -> Vec<[f64; 2]> {
    let (ca, sa) = (angle.cos(), angle.sin());
    points
        .iter()
        .map(|p| {
            let x = p[0] * ca + p[2] * sa;
            let z = -p[0] * sa + p[2] * ca;
            let y = p[1] * 0.86 - z * 0.42;
            let scale = 3.0 / (3.0 - z);
            [x * scale, y * scale]
        })
        .collect()
}

fn segments(g: &mut Geometry, a: &[[f64; 2]], b: &[[f64; 2]], colors: &[[f64; 3]], width: f64) {
    for i in 0..a.len() {
        g.line(&[a[i], b[i]], colors[i], width);
    }
}

fn points_hex(g: &mut Geometry, pts: &[[f64; 2]], radii: &[f64], colors: &[[f64; 3]]) {
    let mut unit = [[0.0; 2]; 6];
    for (k, u) in unit.iter_mut().enumerate() {
        let a = k as f64 * TAU / 6.0;
        *u = [a.cos(), a.sin()];
    }
    for i in 0..pts.len() {
        let p = pts[i];
        let r = radii[i];
        let c = colors[i];
        let v_center = [p[0], p[1], 0.0];
        for k in 0..6 {
            let u0 = unit[k];
            let u1 = unit[(k + 1) % 6];
            g.add_tri(
                v_center,
                [p[0] + r * u0[0], p[1] + r * u0[1], 0.0],
                [p[0] + r * u1[0], p[1] + r * u1[1], 0.0],
                c,
            );
        }
    }
}

pub struct Generative {
    pub key: String,
    pub seed: u64,
    pub params: Map<String, Value>,
    pub accent: [f64; 3],
    pub secondary: [f64; 3],
    cycle: i64,

    // State caches per effect
    p_random: Vec<[f64; 3]>,
    p_targets: Vec<Vec<[f64; 3]>>,

    f_starts: Vec<[f64; 2]>,
    f_ends: Vec<[f64; 2]>,
    f_depths: Vec<usize>,
    f_depth: usize,

    z_paths: Vec<Vec<[f64; 2]>>,

    routes: Option<PlannedRoutes>,
    branches: Vec<Vec<[f64; 2]>>,
}

impl Generative {
    pub fn new(
        key: &str,
        seed: u64,
        params: Map<String, Value>,
        accent: [f64; 3],
        secondary: [f64; 3],
    ) -> Self {
        let mut g = Self {
            key: key.to_string(),
            seed,
            params,
            accent,
            secondary,
            cycle: -1,
            p_random: Vec::new(),
            p_targets: Vec::new(),
            f_starts: Vec::new(),
            f_ends: Vec::new(),
            f_depths: Vec::new(),
            f_depth: 6,
            z_paths: Vec::new(),
            routes: None,
            branches: Vec::new(),
        };
        g.build(seed);
        g
    }

    pub fn update_theme(&mut self, accent: [f64; 3], secondary: [f64; 3]) {
        self.accent = accent;
        self.secondary = secondary;
    }

    pub fn build(&mut self, seed: u64) {
        self.seed = seed;
        let mut rng = StdRng::seed_from_u64(seed);
        match self.key.as_str() {
            "particle_architect" => {
                let n = get_u(&self.params, "particle_count", 1800);
                self.p_random.clear();
                let mut torus = Vec::with_capacity(n);
                let mut cube = Vec::with_capacity(n);
                let mut sphere = Vec::with_capacity(n);
                for i in 0..n {
                    // Normal vec approx via Box-Muller
                    let u1 = rng.r#gen::<f64>().max(1e-9);
                    let u2 = rng.r#gen::<f64>();
                    let g1 = (-2.0 * u1.ln()).sqrt() * (TAU * u2).cos();
                    let u3 = rng.r#gen::<f64>().max(1e-9);
                    let u4 = rng.r#gen::<f64>();
                    let g2 = (-2.0 * u3.ln()).sqrt() * (TAU * u4).cos();
                    let g3 = (-2.0 * u3.ln()).sqrt() * (TAU * u4).sin();
                    let norm = (g1 * g1 + g2 * g2 + g3 * g3).sqrt().max(1e-9);
                    let rad = rng.gen_range(0.7..1.2);
                    self.p_random
                        .push([g1 / norm * rad, g2 / norm * rad, g3 / norm * rad]);

                    let u = i as f64 / n as f64;
                    let v = (i as f64 * 0.61803398875) % 1.0;
                    let theta = u * TAU;
                    let phi = v * TAU;
                    torus.push([
                        (0.48 + 0.17 * phi.cos()) * theta.cos(),
                        0.17 * phi.sin(),
                        (0.48 + 0.17 * phi.cos()) * theta.sin(),
                    ]);

                    let mut c = [
                        rng.gen_range(-0.48..0.48),
                        rng.gen_range(-0.48..0.48),
                        rng.gen_range(-0.48..0.48),
                    ];
                    c[i % 3] = if i % 2 == 1 { 0.48 } else { -0.48 };
                    cube.push(c);

                    let sy = 2.0 * u - 1.0;
                    let sr = (1.0 - sy * sy).max(0.0).sqrt();
                    sphere.push([sr * phi.cos() * 0.58, sy * 0.58, sr * phi.sin() * 0.58]);
                }
                self.p_targets = vec![torus, cube, sphere];
            }
            "fractal_bloom" => {
                self.f_starts.clear();
                self.f_ends.clear();
                self.f_depths.clear();
                let sym = get_u(&self.params, "symmetry", 6);
                let depth = get_u(&self.params, "recursion_depth", 6);
                self.f_depth = depth;
                let mut stack = Vec::new();
                for i in 0..sym {
                    stack.push(([0.0, 0.0], i as f64 * TAU / sym as f64, 0.32, 0usize));
                }
                while let Some((start, angle, len, d)) = stack.pop() {
                    let end = [start[0] + angle.cos() * len, start[1] + angle.sin() * len];
                    self.f_starts.push(start);
                    self.f_ends.push(end);
                    self.f_depths.push(d);
                    if d + 1 < depth {
                        for off in [-0.55, 0.55] {
                            stack.push((end, angle + off, len * 0.63, d + 1));
                        }
                    }
                }
            }
            "zen_geometry" => {
                let s = get_f(&self.params, "symmetry", 7.0);
                let fam = get_u(&self.params, "pattern_family", (seed % 3) as usize);
                let comp = get_u(&self.params, "complexity", 9);
                let mut base_path = Vec::with_capacity(24001);
                for i in 0..=24000 {
                    let a = TAU * i as f64 / 24000.0;
                    let r = match fam {
                        0 => 0.45 + 0.17 * (s * a).cos() + 0.055 * (s * 3.0 * a).cos(),
                        1 => 0.69 * (s * a).cos(),
                        _ => 0.24 + 0.40 * (0.5 + 0.5 * (s * a).sin()),
                    };
                    base_path.push([r * a.cos(), r * a.sin()]);
                }
                self.z_paths.clear();
                for k in 0..comp {
                    let f = if comp > 1 {
                        0.28 + (1.0 - 0.28) * (k as f64 / (comp - 1) as f64)
                    } else {
                        1.0
                    };
                    self.z_paths
                        .push(base_path.iter().map(|p| [p[0] * f, p[1] * f]).collect());
                }
            }
            "circuit_weaver" => {
                let nc = get_u(&self.params, "node_count", 12);
                let od = get_f(&self.params, "obstacle_density", 0.12);
                self.routes = Some(plan_routes(seed, nc, od, 48));
            }
            "circuit_genesis" => {
                let size = 44i32;
                let mut visited = HashSet::new();
                visited.insert((size / 2, size / 2));
                let mut fronts = vec![(size / 2, size / 2)];
                let mut paths = Vec::new();
                let density = get_u(&self.params, "density", 240);
                let dirs = [(1, 0), (0, 1), (-1, 0), (0, -1)];
                for _ in 0..density {
                    if fronts.is_empty() {
                        break;
                    }
                    let fidx = rng.gen_range(0..fronts.len());
                    let start = fronts[fidx];
                    let mut perm = [0usize, 1, 2, 3];
                    perm.shuffle(&mut rng);
                    let mut line: Option<Vec<[f64; 2]>> = None;
                    let mut last_pt = start;
                    for d_i in perm {
                        let d = dirs[d_i];
                        let mut cand = vec![[start.0 as f64, start.1 as f64]];
                        let mut p = start;
                        let steps = rng.gen_range(2..7);
                        for _ in 0..steps {
                            let q = (p.0 + d.0, p.1 + d.1);
                            if visited.contains(&q) || !(2 < q.0 && q.0 < size - 2 && 2 < q.1 && q.1 < size - 2) {
                                break;
                            }
                            visited.insert(q);
                            cand.push([q.0 as f64, q.1 as f64]);
                            p = q;
                        }
                        if cand.len() > 1 {
                            last_pt = p;
                            line = Some(cand);
                            break;
                        }
                    }
                    if let Some(l) = line {
                        paths.push(l);
                        fronts.push(last_pt);
                    } else {
                        fronts.remove(fidx);
                    }
                }
                self.branches = paths;
            }
            _ => {}
        }
    }

    pub fn geometry(&mut self, mut time: f64) -> Geometry {
        let speed_mul = self
            .params
            .get("formation_speed")
            .or_else(|| self.params.get("route_speed"))
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0);
        time *= speed_mul;
        let cycle = (time / 90.0) as i64;
        let t = time % 90.0;
        if cycle != self.cycle {
            if self.cycle >= 0 {
                self.build(self.seed + 1);
            }
            self.cycle = cycle;
        }
        let mut g = Geometry::new();
        let fade = smooth(t / 1.0) * (1.0 - smooth((t - 80.0) / 10.0));
        let acc = self.accent;
        let sec = self.secondary;

        match self.key.as_str() {
            "zen_geometry" => {
                let comp_f = ((t + 8.0) / 36.0).clamp(0.0, 1.0) * self.z_paths.len() as f64;
                let lw = get_f(&self.params, "line_width", 0.8) * 1.8;
                for (i, path) in self.z_paths.iter().enumerate() {
                    let u = (comp_f - i as f64).clamp(0.0, 1.0);
                    let n = (u * (path.len() - 1) as f64) as usize;
                    let col = if i % 2 == 0 {
                        [acc[0] * 1.35 * fade, acc[1] * 1.35 * fade, acc[2] * 1.35 * fade]
                    } else {
                        [
                            (acc[0] * 0.5 + sec[0] * 0.75) * fade,
                            (acc[1] * 0.5 + sec[1] * 0.75) * fade,
                            (acc[2] * 0.5 + sec[2] * 0.75) * fade,
                        ]
                    };
                    if n > 1 {
                        g.line(&path[..n], col, lw);
                    }
                }
                if comp_f > 0.0 && comp_f < self.z_paths.len() as f64 {
                    let idx = comp_f as usize;
                    let n = ((comp_f - idx as f64) * (self.z_paths[idx].len() - 1) as f64) as usize;
                    let pt = self.z_paths[idx][n.min(self.z_paths[idx].len() - 1)];
                    g.disk(pt[0], pt[1], 0.008, [sec[0] * 1.6 * fade, sec[1] * 1.6 * fade, sec[2] * 1.6 * fade], 16, 0.0);
                }
            }
            "fractal_bloom" => {
                let bloom = (((t + 4.5) / 15.0).clamp(0.0, 1.0) * (1.0 - smooth((t - 75.0) / 12.0))) * self.f_depth as f64;
                let angle = time * 0.06;
                let (ca, sa) = (angle.cos(), angle.sin());
                let rot = |p: [f64; 2]| [p[0] * ca + p[1] * sa, -p[0] * sa + p[1] * ca];
                let lw = get_f(&self.params, "line_width", 0.8) * 2.4;
                let max_d = (self.f_depth.saturating_sub(1)).max(1) as f64;
                let tip_d = (self.f_depth.saturating_sub(2)).max(1);
                let mut seg_a = Vec::new();
                let mut seg_b = Vec::new();
                let mut seg_c = Vec::new();
                let mut tip_pts = Vec::new();
                let mut tip_r = Vec::new();
                let mut tip_c = Vec::new();
                for i in 0..self.f_starts.len() {
                    let d = self.f_depths[i];
                    let u = smooth(bloom - d as f64);
                    if u <= 0.0 {
                        continue;
                    }
                    let a = self.f_starts[i];
                    let e = self.f_ends[i];
                    let b = [a[0] + (e[0] - a[0]) * u, a[1] + (e[1] - a[1]) * u];
                    let ar = rot(a);
                    let br = rot(b);
                    let dt_frac = d as f64 / max_d;
                    let col = [
                        (acc[0] * (1.35 - 0.35 * dt_frac) + sec[0] * (0.65 * dt_frac)) * fade,
                        (acc[1] * (1.35 - 0.35 * dt_frac) + sec[1] * (0.65 * dt_frac)) * fade,
                        (acc[2] * (1.35 - 0.35 * dt_frac) + sec[2] * (0.65 * dt_frac)) * fade,
                    ];
                    seg_a.push(ar);
                    seg_b.push(br);
                    seg_c.push(col);
                    if u > 0.85 && d >= tip_d {
                        tip_pts.push(br);
                        tip_r.push(0.006);
                        tip_c.push([sec[0] * 1.45 * fade, sec[1] * 1.45 * fade, sec[2] * 1.45 * fade]);
                    }
                }
                segments(&mut g, &seg_a, &seg_b, &seg_c, lw);
                if !tip_pts.is_empty() {
                    points_hex(&mut g, &tip_pts, &tip_r, &tip_c);
                }
            }
            "particle_architect" => {
                let stage = ((t / 22.0) as usize) % 3;
                let u = smooth(((t % 22.0) - 1.0) / 14.0);
                let prev = if stage == 0 {
                    &self.p_random
                } else {
                    &self.p_targets[stage - 1]
                };
                let target = &self.p_targets[stage];
                let n = target.len();
                let mut pos3 = Vec::with_capacity(n);
                let mut colors = Vec::with_capacity(n);
                let mut radii = Vec::with_capacity(n);
                for i in 0..n {
                    let delay = ((i as f64 * 0.754877) % 1.0) * 0.18;
                    let ind = smooth((u - delay) / (1.0 - delay));
                    let pr = prev[i];
                    let tg = target[i];
                    let mut p = [
                        pr[0] * (1.0 - ind) + tg[0] * ind,
                        pr[1] * (1.0 - ind) + tg[1] * ind,
                        pr[2] * (1.0 - ind) + tg[2] * ind,
                    ];
                    p[1] += (ind * PI).sin() * 0.18 * (i as f64 * 0.37).sin();
                    let zf = 0.30 + 0.70 * (p[2] + 1.0) * 0.5;
                    colors.push([
                        (acc[0] * 1.35 * (1.0 - zf) + sec[0] * 1.50 * zf) * fade,
                        (acc[1] * 1.35 * (1.0 - zf) + sec[1] * 1.50 * zf) * fade,
                        (acc[2] * 1.35 * (1.0 - zf) + sec[2] * 1.50 * zf) * fade,
                    ]);
                    radii.push(0.0038 + 0.0028 * (p[2] + 1.0) * 0.5);
                    pos3.push(p);
                }
                let xy = project(&pos3, 0.2 + time * 0.18);
                points_hex(&mut g, &xy, &radii, &colors);
            }
            "harmonic_sculpture" => {
                let resolve = smooth((t + 2.0) / 22.0);
                let chaos = (1.0 - resolve) * 0.45;
                let rot = 0.2 + time * 0.12;
                let mut p = Vec::with_capacity(2400);
                for i in 0..2400 {
                    let a = TAU * i as f64 / 2399.0;
                    p.push([
                        0.65 * (a * 3.0 + chaos * (time * 0.18).sin()).sin(),
                        0.55 * (a * 4.0).sin(),
                        0.40 * (a * 5.0 + chaos * 2.0).sin(),
                    ]);
                }
                let xy = project(&p, rot);
                let cd = get_f(&self.params, "curve_density", 1.0);
                g.line(&xy, [acc[0] * 1.45 * fade, acc[1] * 1.45 * fade, acc[2] * 1.45 * fade], cd * 2.1);
                let wc = get_u(&self.params, "wave_complexity", 3);
                for k in 0..wc {
                    let shift = if wc > 1 {
                        -0.035 + 0.070 * (k as f64 / (wc - 1) as f64)
                    } else {
                        0.0
                    };
                    let shifted: Vec<[f64; 3]> = p.iter().map(|pt| [pt[0], pt[1] + shift, pt[2]]).collect();
                    let sxy = project(&shifted, rot);
                    g.line(&sxy, [sec[0] * 1.15 * fade, sec[1] * 1.15 * fade, sec[2] * 1.15 * fade], 1.15);
                }
                for k in 0..4 {
                    let idx = (((time * 0.18 + k as f64 * 0.25) % 1.0) * xy.len() as f64) as usize;
                    let pt = xy[idx.min(xy.len() - 1)];
                    g.disk(pt[0], pt[1], 0.011, [sec[0] * 1.6 * fade, sec[1] * 1.6 * fade, sec[2] * 1.6 * fade], 16, 0.0);
                }
            }
            "circuit_weaver" => {
                if let Some(ref routes) = self.routes {
                    let size = 48.0;
                    let scale = 1.38 / size;
                    let mappt = |x: i32, y: i32| -> [f64; 2] {
                        [(x as f64 - size * 0.5) * scale, (y as f64 - size * 0.5) * scale]
                    };
                    if !routes.blocked.is_empty() {
                        let bpts: Vec<[f64; 2]> = routes.blocked.iter().map(|&(x, y)| mappt(x, y)).collect();
                        let br = vec![0.008; bpts.len()];
                        let bc = vec![[acc[0] * 0.35 * fade, acc[1] * 0.35 * fade, acc[2] * 0.35 * fade]; bpts.len()];
                        points_hex(&mut g, &bpts, &br, &bc);
                    }
                    let total = routes.total_distance.max(1) as f64;
                    let amount = ((t + 10.0) / 34.0).clamp(0.0, 1.0) * total;
                    for route in &routes.paths {
                        let n = ((amount - route.reveal_start).clamp(0.0, route.distance as f64) as usize) + 1;
                        let n = n.min(route.points.len());
                        if n > 1 {
                            let pts: Vec<[f64; 2]> = route.points[..n].iter().map(|&(x, y)| mappt(x, y)).collect();
                            g.line(&pts, [acc[0] * 1.35 * fade, acc[1] * 1.35 * fade, acc[2] * 1.35 * fade], 1.9);
                        }
                        if n > 1 && n < route.points.len() {
                            let pt = mappt(route.points[n - 1].0, route.points[n - 1].1);
                            g.disk(pt[0], pt[1], 0.014, [sec[0] * 1.65 * fade, sec[1] * 1.65 * fade, sec[2] * 1.65 * fade], 16, 0.0);
                        }
                    }
                    for &(nx, ny) in &routes.nodes {
                        let p = mappt(nx, ny);
                        g.disk(p[0], p[1], 0.010, [acc[0] * 0.45 * fade, acc[1] * 0.45 * fade, acc[2] * 0.45 * fade], 16, 0.0);
                        g.circle(p[0], p[1], 0.018, [sec[0] * 1.35 * fade, sec[1] * 1.35 * fade, sec[2] * 1.35 * fade], 1.4, 24);
                    }
                    if routes.connected && t > 24.0 {
                        let pm = 0.45 * (0.5 + 0.5 * (t * 2.5).sin());
                        let col = [
                            acc[0] * 1.2 * fade + sec[0] * pm,
                            acc[1] * 1.2 * fade + sec[1] * pm,
                            acc[2] * 1.2 * fade + sec[2] * pm,
                        ];
                        for route in &routes.paths {
                            let pts: Vec<[f64; 2]> = route.points.iter().map(|&(x, y)| mappt(x, y)).collect();
                            g.line(&pts, col, 2.0);
                        }
                    }
                }
            }
            "circuit_genesis" => {
                let amount = (t + 12.0) / 34.0 * self.branches.len() as f64;
                let tw = get_f(&self.params, "trace_width", 0.85) * 2.0;
                for (i, path) in self.branches.iter().enumerate() {
                    let u = (amount - i as f64).clamp(0.0, 1.0);
                    let n = ((u * (path.len() - 1) as f64) as usize + 1).max(1).min(path.len());
                    if n > 1 {
                        let pts: Vec<[f64; 2]> = path[..n]
                            .iter()
                            .map(|p| [(p[0] - 22.0) * 0.032, (p[1] - 22.0) * 0.032])
                            .collect();
                        g.line(&pts, [acc[0] * 1.35 * fade, acc[1] * 1.35 * fade, acc[2] * 1.35 * fade], tw);
                    }
                }
                for (i, path) in self.branches.iter().enumerate() {
                    if i as f64 <= amount && i % 5 == 0
                        && let Some(&last) = path.last()
                    {
                        let x = (last[0] - 22.0) * 0.032;
                        let y = (last[1] - 22.0) * 0.032;
                        g.disk(x, y, 0.008, [acc[0] * 0.45 * fade, acc[1] * 0.45 * fade, acc[2] * 0.45 * fade], 12, 0.0);
                        let mul = (1.05 + 0.35 * (t * 1.6 + i as f64).sin()) * fade;
                        g.circle(x, y, 0.013, [sec[0] * mul, sec[1] * mul, sec[2] * mul], 1.3, 16);
                    }
                }
            }
            _ => {}
        }
        g
    }
}
