use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::{BaseModeState, FONT_MONO};
use crate::modes::ScreensaverMode;
use crate::mpris::MediaInfo;
use crate::theme::{with_alpha, ThemePalette};
use cairo::Context;
use pango::{Alignment, Weight};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::sync::LazyLock;

static GLYPHS: LazyLock<Vec<String>> = LazyLock::new(|| {
    let mut g: Vec<String> = (0xFF66_u32..0xFF9E_u32)
        .filter_map(char::from_u32)
        .map(|c| c.to_string())
        .collect();
    for ch in "0123456789ABCDEF<>/*+=-_~#$@&%|:".chars() {
        g.push(ch.to_string());
    }
    g
});

struct RainDrop {
    col: usize,
    depth: f64,
    y: f64,
    speed: f64,
    length: usize,
    chars: Vec<String>,
    head_char: String,
    mutation_timer: f64,
}

pub struct MatrixMode {
    base: BaseModeState,
    rng: StdRng,
    width: i32,
    height: i32,
    fade_in: f64,
    font_size: f64,
    col_width: f64,
    row_height: f64,
    drops: Vec<RainDrop>,
}

impl MatrixMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        let font_size = config.matrix_font_size as f64;
        let mut m = Self {
            base: BaseModeState::new(theme, config, monitor_index),
            rng: StdRng::seed_from_u64(1337_u64.wrapping_add((monitor_index as u64).wrapping_mul(42))),
            width: 1920,
            height: 1080,
            fade_in: 0.0,
            font_size,
            col_width: font_size * 1.25,
            row_height: font_size * 1.55,
            drops: Vec::new(),
        };
        m.init_drops();
        m
    }

    fn pick_glyph(&mut self) -> String {
        let idx = self.rng.gen_range(0..GLYPHS.len());
        GLYPHS[idx].clone()
    }

    fn init_drops(&mut self) {
        self.rng = StdRng::seed_from_u64(
            1337_u64.wrapping_add((self.base.monitor_index as u64).wrapping_mul(42)),
        );
        let cols = ((self.width as f64 / self.col_width) as usize).max(1);
        let num_drops = (cols as f64 * self.base.config.matrix_density) as usize;
        let speed_scale = self.base.config.matrix_speed;
        let max_len = self.base.config.matrix_rain_length.max(12);
        let depths = [0.35, 0.65, 1.0];
        let max_rows = (self.height as f64 / self.row_height) as f64;

        self.drops.clear();
        for _ in 0..num_drops {
            let col = self.rng.gen_range(0..cols);
            let depth = depths[self.rng.gen_range(0..3)];
            let speed = self.rng.gen_range(12.0..26.0) * speed_scale * (0.6 + 0.4 * depth);
            let length = self.rng.gen_range(12..=max_len);
            let y = self.rng.gen_range(-(length as f64)..max_rows.max(1.0));
            let chars = (0..length + 2).map(|_| self.pick_glyph()).collect();
            let head_char = self.pick_glyph();
            let mutation_timer = self.rng.gen_range(0.05..0.15);
            self.drops.push(RainDrop {
                col,
                depth,
                y,
                speed,
                length,
                chars,
                head_char,
                mutation_timer,
            });
        }
    }
}

impl ScreensaverMode for MatrixMode {
    fn target_fps(&self) -> u32 {
        30
    }

    fn on_resize(&mut self, width: i32, height: i32) {
        if width > 0 && height > 0 && (width != self.width || height != self.height) {
            self.width = width;
            self.height = height;
            self.init_drops();
        }
    }

    fn update(&mut self, dt: f64, _metrics: Option<&SystemMetrics>, _media: Option<&MediaInfo>) {
        self.base.update_base(dt);
        if self.fade_in < 1.0 {
            self.fade_in = (self.fade_in + dt * 1.5).min(1.0);
        }
        let max_rows = (self.height as f64 / self.row_height) as i32 + 2;
        let cols = ((self.width as f64 / self.col_width) as usize).max(1);
        let speed_scale = self.base.config.matrix_speed;
        let max_len = self.base.config.matrix_rain_length.max(12);
        let depths = [0.35, 0.65, 1.0];

        let mut i = 0;
        while i < self.drops.len() {
            let need_mut = {
                let d = &mut self.drops[i];
                d.y += d.speed * dt;
                d.mutation_timer -= dt;
                d.mutation_timer <= 0.0
            };
            if need_mut {
                let hc = self.pick_glyph();
                let rc = self.pick_glyph();
                let mt = self.rng.gen_range(0.05..0.15);
                let idx = self.rng.gen_range(0..self.drops[i].chars.len());
                let d = &mut self.drops[i];
                d.mutation_timer = mt;
                d.head_char = hc;
                d.chars[idx] = rc;
            }
            if self.drops[i].y - self.drops[i].length as f64 > max_rows as f64 {
                let col = self.rng.gen_range(0..cols);
                let depth = depths[self.rng.gen_range(0..3)];
                let speed = self.rng.gen_range(12.0..26.0) * speed_scale * (0.6 + 0.4 * depth);
                let length = self.rng.gen_range(12..=max_len);
                let y = self.rng.gen_range(-((length + 4) as f64)..-1.0);
                let d = &mut self.drops[i];
                d.col = col;
                d.depth = depth;
                d.speed = speed;
                d.length = length;
                d.y = y;
            }
            i += 1;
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

        let fade = self.fade_in * self.base.luminance_factor;
        let head_color = self.base.oled_color(self.base.theme.text_primary_color(fade), 1.0);
        let accent_color = self.base.theme.text_accent_color(1.0);
        let primary_color = self.base.theme.text_secondary_accent_color(1.0);
        let bg_c = self.base.theme.background;
        let (scrim_rgb, scrim_head_a, scrim_tail_a) = if self.base.theme.is_dark {
            ([bg_c[0].min(0.05), bg_c[1].min(0.06), bg_c[2].min(0.08)], 0.72, 0.45)
        } else {
            ([bg_c[0].max(0.92), bg_c[1].max(0.92), bg_c[2].max(0.95)], 0.30, 0.18)
        };

        let layout = self.base.create_pango_layout(
            cr,
            " ",
            FONT_MONO,
            self.font_size,
            Weight::Bold,
            Alignment::Center,
        );
        let h = height as f64;

        for d in &self.drops {
            let x = d.col as f64 * self.col_width + self.col_width * 0.1;
            let head_row = d.y as i32;
            let head_y = head_row as f64 * self.row_height;

            if head_y >= 0.0 && head_y <= h + 20.0 {
                layout.set_text(&d.head_char);
                cr.set_source_rgba(scrim_rgb[0], scrim_rgb[1], scrim_rgb[2], scrim_head_a * fade * d.depth);
                cr.move_to(x + 1.0, head_y + 1.0);
                pangocairo::functions::show_layout(cr, &layout);

                if d.depth > 0.5 {
                    let hc = self.base.oled_color(with_alpha(accent_color, 0.65 * fade * d.depth), 1.0);
                    cr.set_source_rgba(hc[0], hc[1], hc[2], hc[3]);
                    cr.move_to(x - 0.8, head_y - 0.8);
                    pangocairo::functions::show_layout(cr, &layout);
                }

                cr.set_source_rgba(head_color[0], head_color[1], head_color[2], head_color[3]);
                cr.move_to(x, head_y);
                pangocairo::functions::show_layout(cr, &layout);
            }

            let tail_count = d.length.min(d.chars.len());
            for i in 1..tail_count {
                let row = head_row - i as i32;
                let y = row as f64 * self.row_height;
                if y < -20.0 || y > h + 20.0 {
                    continue;
                }
                let decay = 1.0 - (i as f64 / tail_count as f64);
                layout.set_text(&d.chars[i % d.chars.len()]);
                let glyph_c = if i <= 3 {
                    self.base.oled_color(with_alpha(accent_color, (decay * 1.1).min(1.0) * fade * d.depth), 1.0)
                } else {
                    let alpha = decay.powf(1.45) * 0.92 * fade * d.depth;
                    self.base.oled_color(with_alpha(primary_color, alpha), 1.0)
                };
                cr.set_source_rgba(scrim_rgb[0], scrim_rgb[1], scrim_rgb[2], scrim_tail_a * glyph_c[3]);
                cr.move_to(x + 0.8, y + 0.8);
                pangocairo::functions::show_layout(cr, &layout);

                cr.set_source_rgba(glyph_c[0], glyph_c[1], glyph_c[2], glyph_c[3]);
                cr.move_to(x, y);
                pangocairo::functions::show_layout(cr, &layout);
            }
        }
    }
}
