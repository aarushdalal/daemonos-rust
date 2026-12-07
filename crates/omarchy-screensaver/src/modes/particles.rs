use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::BaseModeState;
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::{with_alpha, ThemePalette};
use cairo::Context;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::collections::HashMap;
use std::f64::consts::PI;

struct Particle {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    depth: f64,
    base_radius: f64,
    base_alpha: f64,
    phase: f64,
    color_idx: usize,
}

pub struct ParticlesMode {
    base: BaseModeState,
    particles: Vec<Particle>,
    width: i32,
    height: i32,
    fade_in: f64,
    is_battery: bool,
    target_fps: u32,
}

impl ParticlesMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        let mut m = Self {
            base: BaseModeState::new(theme, config, monitor_index),
            particles: Vec::new(),
            width: 1920,
            height: 1080,
            fade_in: 0.0,
            is_battery: false,
            target_fps: 40,
        };
        m.init_particles();
        m
    }

    fn init_particles(&mut self) {
        let mut rng = StdRng::seed_from_u64(
            42_u64.wrapping_add((self.base.monitor_index as u64).wrapping_mul(1337)),
        );
        let mut base_count = self.base.config.particles_count.min(90);
        if self.is_battery && self.base.config.battery_reduce_fps {
            base_count = ((base_count as f64) * self.base.config.particle_multiplier) as usize;
        }
        let speed_scale = self.base.config.particles_speed * 45.0;
        let w = self.width as f64;
        let h = self.height as f64;

        self.particles.clear();
        for _ in 0..base_count {
            let depth = rng.gen_range(0.2..1.0);
            let angle = rng.gen_range(0.0..(PI * 2.0));
            let speed = rng.gen_range(0.2..0.8) * speed_scale * (0.4 + 0.6 * depth);
            let r_pick: f64 = rng.r#gen();
            let color_idx = if r_pick < 0.55 {
                0
            } else if r_pick < 0.85 {
                1
            } else {
                2
            };
            self.particles.push(Particle {
                x: rng.gen_range(0.0..w),
                y: rng.gen_range(0.0..h),
                vx: angle.cos() * speed,
                vy: angle.sin() * speed,
                depth,
                base_radius: 1.5 + 2.4 * depth,
                base_alpha: 0.45 + 0.52 * depth,
                phase: rng.gen_range(0.0..(PI * 2.0)),
                color_idx,
            });
        }
    }
}

impl ScreensaverMode for ParticlesMode {
    fn target_fps(&self) -> u32 {
        self.target_fps
    }

    fn on_resize(&mut self, width: i32, height: i32) {
        if width > 0 && height > 0 && (width != self.width || height != self.height) {
            self.width = width;
            self.height = height;
            self.init_particles();
        }
    }

    fn update(&mut self, dt: f64, metrics: Option<&SystemMetrics>, _media: Option<&MediaInfo>) {
        self.base.update_base(dt);
        if let Some(m) = metrics
            && self.base.config.battery_auto_detect
        {
            let on_bat = !m.ac_online;
            if on_bat != self.is_battery {
                self.is_battery = on_bat;
                self.target_fps = if on_bat {
                    self.base.config.battery_fps
                } else {
                    50
                };
                self.init_particles();
            }
        }
        if self.fade_in < 1.0 {
            self.fade_in = (self.fade_in + dt * 1.2).min(1.0);
        }

        let w = self.width as f64;
        let h = self.height as f64;
        let attr_x = w * 0.5 + (self.base.time * 0.18).sin() * (w * 0.32);
        let attr_y = h * 0.5 + (self.base.time * 0.14).cos() * (h * 0.28);
        let grav = 2800.0;

        for p in &mut self.particles {
            let dx = attr_x - p.x;
            let dy = attr_y - p.y;
            let dist_sq = dx * dx + dy * dy + 8000.0;
            let dist = dist_sq.sqrt();
            let force = (grav / dist_sq) * p.depth;
            let swirl_x = -dy / dist * force * 1.5;
            let swirl_y = dx / dist * force * 1.5;

            p.vx += ((dx / dist) * force + swirl_x) * dt;
            p.vy += ((dy / dist) * force + swirl_y) * dt;

            let speed_sq = p.vx * p.vx + p.vy * p.vy;
            let max_speed = 90.0 * p.depth;
            if speed_sq > max_speed * max_speed {
                let damp = max_speed / speed_sq.sqrt();
                p.vx *= damp;
                p.vy *= damp;
            }
            p.x += p.vx * dt;
            p.y += p.vy * dt;

            let margin = 25.0;
            if p.x < -margin {
                p.x = w + margin;
            } else if p.x > w + margin {
                p.x = -margin;
            }
            if p.y < -margin {
                p.y = h + margin;
            } else if p.y > h + margin {
                p.y = -margin;
            }
        }
    }

    fn update_theme(&mut self, theme: &ThemePalette) {
        self.base.update_theme(theme);
    }

    fn update_config(&mut self, config: &Config) {
        self.base.update_config(config);
    }

    fn render(&mut self, cr: &Context, width: i32, height: i32, _scale: f64) {
        if width != self.width || height != self.height {
            self.on_resize(width, height);
        }
        self.base.clear_background(cr, width, height);

        let conn_dist = self.base.config.particles_connection_distance.min(130.0);
        let conn_dist_sq = conn_dist * conn_dist;
        let fade = self.fade_in * self.base.luminance_factor;

        let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (idx, p) in self.particles.iter().enumerate() {
            if p.depth < 0.35 {
                continue;
            }
            let cx = (p.x / conn_dist).floor() as i32;
            let cy = (p.y / conn_dist).floor() as i32;
            grid.entry((cx, cy)).or_default().push(idx);
        }

        cr.set_line_width(1.1);
        let line_base = self.base.theme.accent;
        let mut conns = vec![0usize; self.particles.len()];

        let mut keys: Vec<(i32, i32)> = grid.keys().copied().collect();
        keys.sort_unstable();

        for (cx, cy) in keys {
            let cell = &grid[&(cx, cy)];
            for (pos, &i1) in cell.iter().enumerate() {
                if conns[i1] >= 3 {
                    continue;
                }
                let p1 = &self.particles[i1];
                for &i2 in &cell[pos + 1..] {
                    if conns[i2] >= 3 {
                        continue;
                    }
                    let p2 = &self.particles[i2];
                    let dx = p2.x - p1.x;
                    let dy = p2.y - p1.y;
                    let d_sq = dx * dx + dy * dy;
                    if d_sq < conn_dist_sq {
                        let d = d_sq.sqrt();
                        let alpha =
                            (1.0 - d / conn_dist).powf(1.5) * 0.55 * p1.depth.min(p2.depth) * fade;
                        let lc = self.base.oled_color(with_alpha(line_base, alpha), 1.0);
                        cr.set_source_rgba(lc[0], lc[1], lc[2], lc[3]);
                        cr.move_to(p1.x, p1.y);
                        cr.line_to(p2.x, p2.y);
                        let _ = cr.stroke();
                        conns[i1] += 1;
                        conns[i2] += 1;
                        if conns[i1] >= 3 {
                            break;
                        }
                    }
                }
                if conns[i1] >= 3 {
                    continue;
                }
                for (ox, oy) in [(1, 0), (-1, 1), (0, 1), (1, 1)] {
                    if let Some(nb) = grid.get(&(cx + ox, cy + oy)) {
                        for &i2 in nb {
                            if conns[i2] >= 3 {
                                continue;
                            }
                            let p2 = &self.particles[i2];
                            let dx = p2.x - p1.x;
                            let dy = p2.y - p1.y;
                            let d_sq = dx * dx + dy * dy;
                            if d_sq < conn_dist_sq {
                                let d = d_sq.sqrt();
                                let alpha = (1.0 - d / conn_dist).powf(1.5)
                                    * 0.55
                                    * p1.depth.min(p2.depth)
                                    * fade;
                                let lc = self.base.oled_color(with_alpha(line_base, alpha), 1.0);
                                cr.set_source_rgba(lc[0], lc[1], lc[2], lc[3]);
                                cr.move_to(p1.x, p1.y);
                                cr.line_to(p2.x, p2.y);
                                let _ = cr.stroke();
                                conns[i1] += 1;
                                conns[i2] += 1;
                                if conns[i1] >= 3 {
                                    break;
                                }
                            }
                        }
                    }
                    if conns[i1] >= 3 {
                        break;
                    }
                }
            }
        }

        let pals = [
            self.base.theme.accent,
            self.base.theme.secondary,
            self.base.theme.bright_foreground,
        ];
        for p in &self.particles {
            let pulse = 0.85 + 0.15 * (self.base.time * 2.0 + p.phase).sin();
            let r = p.base_radius * pulse;
            let base_col = pals[p.color_idx];
            let alpha = p.base_alpha * fade;
            if p.depth > 0.55 {
                let hc = self.base.oled_color(with_alpha(base_col, alpha * 0.28), 1.0);
                cr.set_source_rgba(hc[0], hc[1], hc[2], hc[3]);
                cr.arc(p.x, p.y, r * 2.6, 0.0, PI * 2.0);
                let _ = cr.fill();
            }
            let cc = self.base.oled_color(with_alpha(base_col, alpha), 1.0);
            cr.set_source_rgba(cc[0], cc[1], cc[2], cc[3]);
            cr.arc(p.x, p.y, r, 0.0, PI * 2.0);
            let _ = cr.fill();
        }
    }
}
