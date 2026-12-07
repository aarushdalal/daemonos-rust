use crate::modes::base::BaseModeState;
use cairo::{Context, RadialGradient};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

pub const TAU: f64 = std::f64::consts::TAU;

pub fn smooth_path(cr: &Context, points: &[(f64, f64)], closed: bool) {
    let n = points.len();
    if n < 2 {
        return;
    }
    cr.new_path();
    cr.move_to(points[0].0, points[0].1);
    let segs = if closed { n } else { n - 1 };
    for i in 0..segs {
        let p0 = if closed {
            points[(i + n - 1) % n]
        } else {
            points[i.saturating_sub(1)]
        };
        let p1 = points[i % n];
        let p2 = points[(i + 1) % n];
        let p3 = if closed {
            points[(i + 2) % n]
        } else {
            points[(i + 2).min(n - 1)]
        };
        cr.curve_to(
            p1.0 + (p2.0 - p0.0) / 6.0,
            p1.1 + (p2.1 - p0.1) / 6.0,
            p2.0 - (p3.0 - p1.0) / 6.0,
            p2.1 - (p3.1 - p1.1) / 6.0,
            p2.0,
            p2.1,
        );
    }
    if closed {
        cr.close_path();
    }
}

pub fn halo(cr: &Context, x: f64, y: f64, radius: f64, color: [f64; 4], alpha: f64) {
    cr.new_path();
    let grad = RadialGradient::new(x, y, 0.0, x, y, radius.max(0.1));
    grad.add_color_stop_rgba(0.0, color[0], color[1], color[2], alpha);
    grad.add_color_stop_rgba(0.35, color[0], color[1], color[2], alpha * 0.25);
    grad.add_color_stop_rgba(1.0, color[0], color[1], color[2], 0.0);
    let _ = cr.set_source(&grad);
    cr.arc(x, y, radius, 0.0, TAU);
    let _ = cr.fill();
}

pub struct AmbientState {
    pub rng: StdRng,
    pub width: i32,
    pub height: i32,
    pub fade_in: f64,
    pub stars: Vec<(f64, f64, f64, f64)>,
}

impl AmbientState {
    pub fn new(monitor_index: usize) -> Self {
        let seed = 7301_u64.wrapping_add((monitor_index as u64).wrapping_mul(1337));
        let mut rng = StdRng::seed_from_u64(seed);
        let stars = (0..52)
            .map(|_| {
                (
                    rng.r#gen::<f64>(),
                    rng.r#gen::<f64>(),
                    rng.gen_range(0.5..1.5),
                    rng.r#gen::<f64>() * TAU,
                )
            })
            .collect();
        Self {
            rng,
            width: 1920,
            height: 1080,
            fade_in: 0.0,
            stars,
        }
    }

    pub fn update(&mut self, dt: f64) {
        self.fade_in = (self.fade_in + dt.max(0.0) * 0.65).min(1.0);
    }

    pub fn fade(&self, base: &BaseModeState) -> f64 {
        let lf = if base.theme.is_dark {
            base.luminance_factor
        } else {
            1.0
        };
        self.fade_in * lf
    }

    pub fn anchor(&self, base: &BaseModeState, w: f64, h: f64) -> (f64, f64) {
        (
            w * 0.5 + (base.burn_x + base.jitter_x) * 0.22,
            h * 0.5 + (base.burn_y + base.jitter_y) * 0.22,
        )
    }

    pub fn starfield(&self, base: &BaseModeState, cr: &Context, w: f64, h: f64, strength: f64) {
        let c = base.theme.foreground;
        let fade = self.fade(base);
        let min_dim = w.min(h);
        for &(u, v, r, phase) in &self.stars {
            cr.new_sub_path();
            cr.arc(u * w, v * h, r * min_dim / 1080.0, 0.0, TAU);
            cr.set_source_rgba(
                c[0],
                c[1],
                c[2],
                strength * fade * (0.12 + 0.10 * (base.time * 0.15 + phase).sin()),
            );
            let _ = cr.fill();
        }
    }
}
