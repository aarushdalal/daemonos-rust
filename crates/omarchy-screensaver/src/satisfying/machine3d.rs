use std::f64::consts::TAU;

pub type Tri = [[f64; 3]; 3];

pub struct Mesh {
    pub faces: Vec<Tri>,
    pub colors: Vec<[f64; 3]>,
}

pub fn extrude(poly: &[[f64; 2]], depth: f64, color: [f64; 3]) -> Mesh {
    let n = poly.len();
    let lo: Vec<[f64; 3]> = poly.iter().map(|p| [p[0], p[1], -depth * 0.5]).collect();
    let hi: Vec<[f64; 3]> = poly.iter().map(|p| [p[0], p[1], depth * 0.5]).collect();
    let mut center_lo = [0.0; 3];
    let mut center_hi = [0.0; 3];
    for i in 0..n {
        for k in 0..3 {
            center_lo[k] += lo[i][k] / n as f64;
            center_hi[k] += hi[i][k] / n as f64;
        }
    }
    let mut faces = Vec::with_capacity(n * 4);
    for i in 0..n {
        let j = (i + 1) % n;
        faces.push([center_hi, hi[i], hi[j]]);
        faces.push([center_lo, lo[j], lo[i]]);
        faces.push([lo[i], lo[j], hi[i]]);
        faces.push([hi[i], lo[j], hi[j]]);
    }
    let colors = vec![color; faces.len()];
    Mesh { faces, colors }
}

pub fn ring(ro: f64, ri: f64, depth: f64, color: [f64; 3], n: usize) -> Mesh {
    let mut ro_lo = Vec::with_capacity(n);
    let mut ro_hi = Vec::with_capacity(n);
    let mut ri_lo = Vec::with_capacity(n);
    let mut ri_hi = Vec::with_capacity(n);
    for i in 0..n {
        let a = TAU * i as f64 / n as f64;
        let (ca, sa) = (a.cos(), a.sin());
        ro_lo.push([ro * ca, ro * sa, -depth * 0.5]);
        ro_hi.push([ro * ca, ro * sa, depth * 0.5]);
        ri_lo.push([ri * ca, ri * sa, -depth * 0.5]);
        ri_hi.push([ri * ca, ri * sa, depth * 0.5]);
    }
    let v = [&ro_lo, &ro_hi, &ri_lo, &ri_hi];
    let mut faces = Vec::with_capacity(n * 8);
    for (outer, inner) in [(1, 3), (2, 0), (0, 1), (3, 2)] {
        for i in 0..n {
            let j = (i + 1) % n;
            faces.push([v[outer][i], v[outer][j], v[inner][i]]);
            faces.push([v[inner][i], v[outer][j], v[inner][j]]);
        }
    }
    let colors = vec![color; faces.len()];
    Mesh { faces, colors }
}

pub fn cylinder(r: f64, depth: f64, color: [f64; 3], n: usize) -> Mesh {
    let poly: Vec<[f64; 2]> = (0..n)
        .map(|i| {
            let a = TAU * i as f64 / n as f64;
            [r * a.cos(), r * a.sin()]
        })
        .collect();
    extrude(&poly, depth, color)
}

pub fn box_mesh(w: f64, h: f64, d: f64, color: [f64; 3]) -> Mesh {
    extrude(
        &[[-w * 0.5, -h * 0.5], [w * 0.5, -h * 0.5], [w * 0.5, h * 0.5], [-w * 0.5, h * 0.5]],
        d,
        color,
    )
}

pub fn gear(n: usize, module: f64, depth: f64) -> Mesh {
    let tooth_prof = [-0.72, -0.72, -0.3, 0.63, 0.63, 0.63, -0.3, -0.72];
    let total = n * 8;
    let mut ro_lo = Vec::with_capacity(total);
    let mut ro_hi = Vec::with_capacity(total);
    let mut ri_lo = Vec::with_capacity(total);
    let mut ri_hi = Vec::with_capacity(total);
    let r_in = n as f64 * module * 0.32;
    for i in 0..total {
        let a = (i as f64 + 0.5) * TAU / total as f64;
        let r = n as f64 * module * 0.5 + tooth_prof[i % 8] * module;
        let (ca, sa) = (a.cos(), a.sin());
        ro_lo.push([r * ca, r * sa, -depth * 0.5]);
        ro_hi.push([r * ca, r * sa, depth * 0.5]);
        ri_lo.push([r_in * ca, r_in * sa, -depth * 0.5]);
        ri_hi.push([r_in * ca, r_in * sa, depth * 0.5]);
    }
    let v = [&ro_lo, &ro_hi, &ri_lo, &ri_hi];
    let mut faces = Vec::new();
    for (outer, inner) in [(1, 3), (2, 0), (0, 1), (3, 2)] {
        for i in 0..total {
            let j = (i + 1) % total;
            faces.push([v[outer][i], v[outer][j], v[inner][i]]);
            faces.push([v[inner][i], v[outer][j], v[inner][j]]);
        }
    }
    let mut colors = vec![[0.30, 0.33, 0.37]; faces.len()];

    for k in 0..5 {
        let mut sp = box_mesh(n as f64 * module * 0.28, 0.015, depth, [0.26, 0.29, 0.33]);
        let a = k as f64 * TAU / 5.0;
        let (ca, sa) = (a.cos(), a.sin());
        for tri in &mut sp.faces {
            for vert in tri.iter_mut() {
                let x = vert[0] + n as f64 * module * 0.18;
                let y = vert[1];
                vert[0] = x * ca - y * sa;
                vert[1] = x * sa + y * ca;
            }
        }
        faces.extend(sp.faces);
        colors.extend(sp.colors);
    }

    let hub = ring(
        n as f64 * module * 0.105,
        n as f64 * module * 0.045,
        depth * 1.4,
        [0.38, 0.41, 0.45],
        24,
    );
    faces.extend(hub.faces);
    colors.extend(hub.colors);
    Mesh { faces, colors }
}

pub struct MachinePart {
    pub mesh: Mesh,
    pub pos: [f64; 3],
    pub rotate: bool,
    pub stage: f64,
    pub axis: usize,
    pub offset: [f64; 3],
}

pub struct PrecisionMachine {
    pub parts: Vec<MachinePart>,
}

impl PrecisionMachine {
    pub fn new(seed: u64) -> Self {
        let mut pm = Self { parts: Vec::new() };
        pm.build(seed);
        pm
    }

    fn add_part(&mut self, mesh: Mesh, pos: [f64; 3], rotate: bool, stage: f64, axis: usize) {
        let idx = self.parts.len() as isize;
        let ox = ((idx % 7) - 3) as f64 * 0.07;
        let oy = (((idx / 7) % 5) - 2) as f64 * 0.07;
        let sgn = if idx % 2 == 1 { -1.0 } else { 1.0 };
        let oz = sgn * (0.35 + (idx % 5) as f64 * 0.06);
        self.parts.push(MachinePart {
            mesh,
            pos,
            rotate,
            stage,
            axis,
            offset: [ox, oy, oz],
        });
    }

    pub fn build(&mut self, seed: u64) {
        self.parts.clear();
        let (nx, ny) = if seed % 2 == 1 { (4, 3) } else { (5, 2) };
        let module = 0.0082;
        let n = 32usize;
        let r = n as f64 * module * 0.5;
        let dark = [0.11, 0.13, 0.16];
        let metal = [0.27, 0.30, 0.34];
        let bright = [0.39, 0.43, 0.48];
        let width = (nx - 1) as f64 * 2.0 * r + 0.28;
        let height = (ny - 1) as f64 * 2.0 * r + 0.28;

        for y in [-height * 0.5, height * 0.5] {
            self.add_part(box_mesh(width, 0.055, 0.08, dark), [0.0, y, -0.11], false, 1.0, 0);
            self.add_part(box_mesh(width, 0.016, 0.016, metal), [0.0, y + 0.021, -0.055], false, 4.0, 0);
        }
        for x in [-width * 0.5, width * 0.5] {
            self.add_part(box_mesh(0.055, height, 0.08, dark), [x, 0.0, -0.11], false, 2.0, 0);
        }
        for x in [-width * 0.5, width * 0.5] {
            for y in [-height * 0.5, height * 0.5] {
                self.add_part(cylinder(0.025, 0.35, metal, 16), [x, y, 0.02], false, 7.0, 0);
            }
        }
        for row in 0..ny {
            for col in 0..nx {
                let x = (col as f64 - (nx - 1) as f64 * 0.5) * 2.0 * r;
                let y = (row as f64 - (ny - 1) as f64 * 0.5) * 2.0 * r;
                let axis = (row + col) % 2;
                let idx = (row * nx + col) as f64;
                self.add_part(cylinder(0.010, 0.31, metal, 16), [x, y, 0.015], false, 10.0 + idx * 0.20, axis);
                for (z, side) in [(-0.105, -1.0), (0.105, 1.0)] {
                    self.add_part(box_mesh(0.078, 0.068, 0.026, dark), [x, y, z], false, 19.0 + idx * 0.25 + side, axis);
                    self.add_part(ring(0.024, 0.012, 0.015, bright, 24), [x, y, z + side * 0.021], false, 25.0 + idx * 0.20, axis);
                    self.add_part(ring(0.028, 0.014, 0.009, metal, 24), [x, y, z + side * 0.035], true, 31.0 + idx * 0.18, axis);
                    self.add_part(cylinder(0.019, 0.018, bright, 6), [x, y, z + side * 0.050], true, 55.0 + idx * 0.15, axis);
                    for (dx, dy) in [(-0.027, -0.022), (-0.027, 0.022), (0.027, -0.022), (0.027, 0.022)] {
                        self.add_part(cylinder(0.0065, 0.014, metal, 6), [x + dx, y + dy, z + side * 0.018], false, 58.0 + idx * 0.10 + side * 0.5, axis);
                    }
                }
                self.add_part(gear(n, module, 0.027), [x, y, 0.028], true, 37.0 + idx * 0.70, axis);
                self.add_part(ring(0.018, 0.010, 0.011, metal, 24), [x, y, -0.025], true, 33.0 + idx * 0.2, axis);
                self.add_part(ring(0.018, 0.010, 0.011, metal, 24), [x, y, 0.063], true, 49.0 + idx * 0.2, axis);
                self.add_part(box_mesh(0.006, 0.016, 0.04, bright), [x + 0.010, y, 0.03], true, 35.0 + idx * 0.2, axis);
            }
        }
    }
}
