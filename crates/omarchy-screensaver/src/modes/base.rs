use crate::config::Config;
use crate::theme::{with_alpha, Rgba, ThemePalette};
use crate::wallpaper::with_wallpaper_manager;
use cairo::{Context, Operator};
use pango::{Alignment, EllipsizeMode, FontDescription, Layout, Weight};
use std::collections::HashMap;
use std::f64::consts::PI;

pub const FONT_MONO: &str = "JetBrainsMono Nerd Font, JetBrains Mono, monospace";
pub const FONT_SANS: &str = "Liberation Sans, Adwaita Sans, Noto Sans, sans-serif";

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct FontKey {
    family: &'static str,
    size_scaled: i32,
    weight_bits: i32,
}

fn weight_to_i32(w: Weight) -> i32 {
    match w {
        Weight::Light => 300,
        Weight::Normal => 400,
        Weight::Medium => 500,
        Weight::Semibold => 600,
        Weight::Bold => 700,
        _ => 400,
    }
}

pub struct BaseModeState {
    pub theme: ThemePalette,
    pub config: Config,
    pub monitor_index: usize,
    pub time: f64,
    pub burn_x: f64,
    pub burn_y: f64,
    pub luminance_factor: f64,
    pub jitter_x: f64,
    pub jitter_y: f64,
    last_jitter_time: f64,
    font_cache: HashMap<FontKey, FontDescription>,
    shared_layout: Option<Layout>,
}

impl BaseModeState {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        Self {
            theme,
            config,
            monitor_index,
            time: 0.0,
            burn_x: 0.0,
            burn_y: 0.0,
            luminance_factor: 1.0,
            jitter_x: 0.0,
            jitter_y: 0.0,
            last_jitter_time: 0.0,
            font_cache: HashMap::new(),
            shared_layout: None,
        }
    }

    pub fn update_theme(&mut self, theme: &ThemePalette) {
        self.theme = theme.clone();
    }

    pub fn update_config(&mut self, config: &Config) {
        self.config = config.clone();
    }

    pub fn update_base(&mut self, dt: f64) {
        self.time += dt;
        if self.config.burn_in_protection || self.config.oled_mode {
            let freq_x = 0.0032;
            let freq_y = 0.0025;
            let phase = (self.monitor_index as f64) * 1.5708;
            self.burn_x = (self.time * freq_x + phase).sin() * 65.0
                + (self.time * 0.008 + phase * 0.5).sin() * 12.0;
            self.burn_y = (self.time * freq_y + phase).cos() * 45.0
                + (self.time * 0.006 + phase * 0.5).cos() * 8.0;

            if self.time - self.last_jitter_time > 60.0 {
                self.last_jitter_time = self.time;
                let step = (self.time / 60.0) as i64;
                self.jitter_x = ((step * 7).rem_euclid(5) - 2) as f64 * 0.75;
                self.jitter_y = ((step * 11).rem_euclid(5) - 2) as f64 * 0.75;
            }
            self.luminance_factor = 0.90 + 0.08 * (self.time * 0.04).sin();
        } else {
            self.burn_x = 0.0;
            self.burn_y = 0.0;
            self.jitter_x = 0.0;
            self.jitter_y = 0.0;
            self.luminance_factor = 1.0;
        }
    }

    fn font_desc(&mut self, family: &'static str, pt: f64, weight: Weight) -> &FontDescription {
        let size_scaled = (pt * (pango::SCALE as f64)) as i32;
        let key = FontKey {
            family,
            size_scaled,
            weight_bits: weight_to_i32(weight),
        };
        self.font_cache.entry(key).or_insert_with(|| {
            let mut d = FontDescription::new();
            d.set_family(family);
            d.set_size(size_scaled);
            d.set_weight(weight);
            d
        })
    }

    pub fn oled_color(&self, rgba: Rgba, alpha_mult: f64) -> Rgba {
        let factor = if self.theme.is_dark {
            self.luminance_factor
        } else {
            1.0
        };
        [
            rgba[0],
            rgba[1],
            rgba[2],
            (rgba[3] * alpha_mult * factor).clamp(0.0, 1.0),
        ]
    }

    pub fn clear_background(&self, cr: &Context, width: i32, height: i32) {
        if width > 64 && height > 64 {
            let surf = with_wallpaper_manager(|wm| wm.get_cairo_surface(width as u32, height as u32));
            if let Some(surf) = surf {
                let _ = cr.save();
                cr.set_operator(Operator::Source);
                let bg = self.theme.background;
                cr.set_source_rgba(bg[0], bg[1], bg[2], 1.0);
                let _ = cr.paint();
                cr.set_operator(Operator::Over);
                let _ = cr.set_source_surface(&surf, 0.0, 0.0);
                let _ = cr.paint();
                let _ = cr.restore();
                return;
            }
        }
        let _ = cr.save();
        cr.set_operator(Operator::Source);
        let opacity = self.config.background_opacity;
        if self.config.oled_mode && self.theme.is_dark {
            cr.set_source_rgba(0.0, 0.0, 0.0, opacity);
        } else {
            let bg = self.theme.background;
            cr.set_source_rgba(bg[0], bg[1], bg[2], bg[3] * opacity);
        }
        let _ = cr.paint();
        let _ = cr.restore();
    }

    pub fn create_pango_layout(
        &mut self,
        cr: &Context,
        text: &str,
        family: &'static str,
        pt: f64,
        weight: Weight,
        align: Alignment,
    ) -> Layout {
        let layout = pangocairo::functions::create_layout(cr);
        let desc = self.font_desc(family, pt, weight).clone();
        layout.set_font_description(Some(&desc));
        layout.set_text(text);
        layout.set_alignment(align);
        layout
    }

    fn configure_layout(
        &mut self,
        cr: &Context,
        text: &str,
        family: &'static str,
        pt: f64,
        weight: Weight,
        max_width: Option<f64>,
    ) -> Layout {
        let desc = self.font_desc(family, pt, weight).clone();
        let layout = match self.shared_layout.take() {
            Some(l) => {
                pangocairo::functions::update_layout(cr, &l);
                l
            }
            None => pangocairo::functions::create_layout(cr),
        };
        layout.set_font_description(Some(&desc));
        layout.set_text(text);
        layout.set_alignment(Alignment::Left);
        if let Some(mw) = max_width {
            layout.set_width((mw * (pango::SCALE as f64)) as i32);
            layout.set_ellipsize(EllipsizeMode::End);
        } else {
            layout.set_width(-1);
            layout.set_ellipsize(EllipsizeMode::None);
        }
        layout.set_single_paragraph_mode(true);
        self.shared_layout = Some(layout.clone());
        layout
    }

    pub fn measure_text(
        &mut self,
        cr: &Context,
        text: &str,
        family: &'static str,
        pt: f64,
        weight: Weight,
        max_width: Option<f64>,
    ) -> (f64, f64) {
        let layout = self.configure_layout(cr, text, family, pt, weight, max_width);
        let (w, h) = layout.pixel_size();
        (w as f64, h as f64)
    }

    pub fn fit_font_size(
        &mut self,
        cr: &Context,
        text: &str,
        family: &'static str,
        start_pt: f64,
        min_pt: f64,
        max_width: f64,
        weight: Weight,
    ) -> f64 {
        let mut size = start_pt;
        while size > min_pt {
            let (w, _) = self.measure_text(cr, text, family, size, weight, None);
            if w <= max_width {
                return size;
            }
            size = (size - 1.0).max(min_pt);
        }
        min_pt
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text(
        &mut self,
        cr: &Context,
        text: &str,
        x: f64,
        y: f64,
        family: &'static str,
        pt: f64,
        color_rgba: Rgba,
        align: &str,
        weight: Weight,
        glow: bool,
        max_width: Option<f64>,
        shadow: bool,
        backdrop: bool,
        backdrop_alpha: f64,
    ) -> (f64, f64) {
        let layout = self.configure_layout(cr, text, family, pt, weight, max_width);
        let (iw, ih) = layout.pixel_size();
        let (w, h) = (iw as f64, ih as f64);

        let render_x = match align {
            "center" => x - w * 0.5,
            "right" => x - w,
            _ => x,
        };
        let render_y = y - h * 0.5;
        let alpha = color_rgba[3];

        if backdrop && w > 0.0 && h > 0.0 && alpha > 0.02 {
            let pad_x = (pt * 0.65).max(8.0);
            let pad_y = (pt * 0.30).max(3.5);
            let bx = render_x - pad_x;
            let by = render_y - pad_y;
            let bw = w + pad_x * 2.0;
            let bh = h + pad_y * 2.0;
            let br = (bh * 0.48).min(10.0);
            self.draw_glass_box(
                cr,
                bx,
                by,
                bw,
                bh,
                br,
                backdrop_alpha * (alpha / 0.75).min(1.0),
                0.28,
            );
        }

        if shadow && alpha > 0.02 {
            let bg_c = self.theme.background;
            if self.theme.is_dark {
                let scrim_a = (alpha * 0.68).min(0.80);
                cr.set_source_rgba(bg_c[0].min(0.06), bg_c[1].min(0.06), bg_c[2].min(0.08), scrim_a);
                for &(dx, dy) in &[(0.0, 1.1), (-0.7, 0.7), (0.7, 0.7)] {
                    cr.move_to(render_x + dx, render_y + dy);
                    pangocairo::functions::show_layout(cr, &layout);
                }
            } else {
                let scrim_a = (alpha * 0.22).min(0.28);
                cr.set_source_rgba(bg_c[0].max(0.94), bg_c[1].max(0.94), bg_c[2].max(0.96), scrim_a);
                cr.move_to(render_x, render_y + 0.8);
                pangocairo::functions::show_layout(cr, &layout);
            }
        }

        if glow && self.theme.is_dark {
            let g = with_alpha(color_rgba, color_rgba[3] * 0.28);
            cr.set_source_rgba(g[0], g[1], g[2], g[3]);
            cr.move_to(render_x - 1.0, render_y - 1.0);
            pangocairo::functions::show_layout(cr, &layout);
            cr.move_to(render_x + 1.0, render_y + 1.0);
            pangocairo::functions::show_layout(cr, &layout);
        }

        cr.set_source_rgba(color_rgba[0], color_rgba[1], color_rgba[2], color_rgba[3]);
        cr.move_to(render_x, render_y);
        pangocairo::functions::show_layout(cr, &layout);

        (w, h)
    }

    pub fn draw_glass_box(
        &self,
        cr: &Context,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        r: f64,
        alpha: f64,
        border_alpha: f64,
    ) {
        let bg = self.theme.surface;
        self.draw_rounded_rect(cr, x, y, w, h, r);
        cr.set_source_rgba(bg[0], bg[1], bg[2], alpha.clamp(0.0, 1.0));
        let _ = cr.fill_preserve();
        let bc = self.theme.card_border_color(1.0);
        let ba = if alpha > 0.0 {
            (border_alpha * alpha / 0.76).clamp(0.0, 1.0)
        } else {
            0.0
        };
        cr.set_source_rgba(bc[0], bc[1], bc[2], ba);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
    }

    pub fn draw_rounded_rect(&self, cr: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
        let r = r.clamp(0.0, (w * 0.5).min(h * 0.5));
        cr.new_sub_path();
        cr.arc(x + w - r, y + r, r, -PI * 0.5, 0.0);
        cr.arc(x + w - r, y + h - r, r, 0.0, PI * 0.5);
        cr.arc(x + r, y + h - r, r, PI * 0.5, PI);
        cr.arc(x + r, y + r, r, PI, 1.5 * PI);
        cr.close_path();
    }
}
