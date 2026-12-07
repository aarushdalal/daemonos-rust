use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::{BaseModeState, FONT_MONO, FONT_SANS};
use crate::modes::studio::{smooth_path, TAU};
use crate::modes::{create_mode, ScreensaverMode};
use crate::mpris::{load_art_surface_async, DecodedArt, MediaInfo, MprisClient};
use crate::theme::{mix_rgba, with_alpha, Rgba, ThemePalette};
use crate::wallpaper::with_wallpaper_manager;
use cairo::{Antialias, Context, Filter, Format, ImageSurface, LinearGradient, Operator, RadialGradient};
use pango::Weight;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::{Arc, Mutex};

struct WaveSpec {
    attack: f64,
    release: f64,
    lift: f64,
    stroke_width: f64,
    fill_alpha: (f64, f64),
    stroke_alpha: (f64, f64),
    glow_width: f64,
}

const WAVE_SPECS: [WaveSpec; 2] = [
    WaveSpec {
        attack: 13.0,
        release: 4.2,
        lift: 255.0,
        stroke_width: 1.5,
        fill_alpha: (0.14, 0.14),
        stroke_alpha: (0.28, 0.22),
        glow_width: 0.0,
    },
    WaveSpec {
        attack: 28.0,
        release: 9.0,
        lift: 360.0,
        stroke_width: 2.6,
        fill_alpha: (0.18, 0.16),
        stroke_alpha: (0.78, 0.20),
        glow_width: 9.0,
    },
];

const WAVE_SAMPLES: usize = 55;

struct RenderCaches {
    key: (i32, i32, String, bool, String, String, String),
    bg_with_scrim: Option<ImageSurface>,
    bloom_surf: ImageSurface,
    halo_surf: ImageSurface,
    layer_colors: [Rgba; 2],
    bar_accent: Rgba,
    bar_secondary: Rgba,
    mid_mix: Rgba,
    crest_color: Rgba,
}

pub struct VisualizerMode {
    base: BaseModeState,
    width: i32,
    height: i32,
    bar_count: usize,
    mpris: MprisClient,
    media_info: Option<MediaInfo>,
    target_fps: u32,
    fade_in: f64,

    smoothing_mode: String,
    monstercat: f64,
    gravity: f64,
    waves: bool,

    smooth_bands: Vec<f64>,
    peak_bands: Vec<f64>,
    cava_peak: Vec<f64>,
    cava_fall: Vec<f64>,
    cava_peak_cap: Vec<f64>,
    peak_cap_fall: Vec<f64>,
    peak_holds: Vec<f64>,

    layer_bands: [Vec<f64>; 2],
    layer_energy: [f64; 2],
    idle_phase: f64,
    energy_baseline: f64,
    transient_energy: f64,
    beat_flash: f64,

    bass_energy: f64,
    mid_energy: f64,
    treble_energy: f64,
    signal_active: bool,
    idle_time: f64,

    stardust: Vec<(f64, f64, f64, f64)>,

    art_requested_url: String,
    art_shared: Arc<Mutex<(String, Option<DecodedArt>)>>,
    art_surface_cache: (String, Option<ImageSurface>),

    caches: Option<RenderCaches>,
    measure_cache: HashMap<(String, String, i32), (f64, f64)>,
    card_layout_cache: HashMap<(String, String, i32, i32), (f64, f64, f64)>,

    fallback_mode: Option<Box<dyn ScreensaverMode>>,
}

impl VisualizerMode {
    pub fn new(theme: ThemePalette, config: Config, monitor_index: usize) -> Self {
        let bar_count = config.visualizer_bar_count.clamp(8, 64);
        let mut rng = StdRng::seed_from_u64(1337_u64.wrapping_add((monitor_index as u64).wrapping_mul(99)));
        let stardust = (0..22)
            .map(|_| {
                (
                    rng.r#gen(),
                    rng.r#gen(),
                    rng.gen_range(0.7..1.6),
                    rng.r#gen::<f64>() * TAU,
                )
            })
            .collect();

        let fallback = config.visualizer_fallback_mode.to_lowercase();
        let fallback_mode = if !matches!(
            fallback.as_str(),
            "selected" | "auto" | "idle" | "visualizer" | ""
        ) {
            Some(create_mode(&fallback, theme.clone(), config.clone(), monitor_index))
        } else {
            None
        };

        Self {
            base: BaseModeState::new(theme, config.clone(), monitor_index),
            width: 1920,
            height: 1080,
            bar_count,
            mpris: MprisClient::new(bar_count),
            media_info: None,
            target_fps: 60,
            fade_in: 0.0,
            smoothing_mode: config.visualizer_smoothing.clone(),
            monstercat: config.visualizer_monstercat,
            gravity: config.visualizer_gravity,
            waves: config.visualizer_waves,
            smooth_bands: vec![0.0; bar_count],
            peak_bands: vec![0.0; bar_count],
            cava_peak: vec![0.0; bar_count],
            cava_fall: vec![0.0; bar_count],
            cava_peak_cap: vec![0.0; bar_count],
            peak_cap_fall: vec![0.0; bar_count],
            peak_holds: vec![0.15; bar_count],
            layer_bands: [vec![0.0; bar_count], vec![0.0; bar_count]],
            layer_energy: [0.0; 2],
            idle_phase: 0.0,
            energy_baseline: 0.0,
            transient_energy: 0.0,
            beat_flash: 0.0,
            bass_energy: 0.0,
            mid_energy: 0.0,
            treble_energy: 0.0,
            signal_active: false,
            idle_time: 0.0,
            stardust,
            art_requested_url: String::new(),
            art_shared: Arc::new(Mutex::new((String::new(), None))),
            art_surface_cache: (String::new(), None),
            caches: None,
            measure_cache: HashMap::new(),
            card_layout_cache: HashMap::new(),
            fallback_mode,
        }
    }

    fn invalidate_caches(&mut self) {
        self.caches = None;
        self.measure_cache.clear();
        self.card_layout_cache.clear();
    }

    fn resolve_secondary_color(&self, bar_accent: Rgba) -> Rgba {
        let raw_sec = self.base.theme.graphic_secondary_color(1.0);
        let dist = ((bar_accent[0] - raw_sec[0]).powi(2)
            + (bar_accent[1] - raw_sec[1]).powi(2)
            + (bar_accent[2] - raw_sec[2]).powi(2))
        .sqrt();
        if dist < 0.16 {
            let cyan_col = self.base.theme.graphic_color(self.base.theme.cyan, 1.0, 2.8);
            mix_rgba(raw_sec, cyan_col, 0.50)
        } else {
            raw_sec
        }
    }

    fn ensure_caches(&mut self, width: i32, height: i32) {
        let key = (
            width,
            height,
            self.base.theme.name.clone(),
            self.base.theme.is_dark,
            self.base.theme.hex_accent.clone(),
            self.base.theme.hex_secondary.clone(),
            self.base.theme.hex_background.clone(),
        );
        if self.caches.as_ref().is_some_and(|c| c.key == key) {
            return;
        }
        let bar_accent = self.base.theme.graphic_accent_color(1.0);
        let bar_secondary = self.resolve_secondary_color(bar_accent);
        let deep_accent = self.base.theme.graphic_color(self.base.theme.dark_accent, 1.0, 2.2);
        let crest_color = self.base.theme.text_primary_color(1.0);
        let mid_mix = mix_rgba(bar_accent, bar_secondary, 0.5);
        let bg = self.base.theme.background;

        let mut bg_with_scrim = None;
        if width > 64 && height > 64
            && let Some(wp) = with_wallpaper_manager(|wm| wm.get_cairo_surface(width as u32, height as u32))
            && let Ok(comb) = ImageSurface::create(Format::ARgb32, width, height)
            && let Ok(ccr) = Context::new(&comb)
        {
            ccr.set_operator(Operator::Source);
            ccr.set_source_rgba(bg[0], bg[1], bg[2], 1.0);
            let _ = ccr.paint();
            ccr.set_operator(Operator::Over);
            let _ = ccr.set_source_surface(&wp, 0.0, 0.0);
            let _ = ccr.paint();

            let (wf, hf) = (width as f64, height as f64);
            let scrim_h = (hf * 0.52).max(32.0);
            let lg = LinearGradient::new(0.0, hf - scrim_h, 0.0, hf);
            if self.base.theme.is_dark {
                lg.add_color_stop_rgba(0.0, bg[0], bg[1], bg[2], 0.0);
                lg.add_color_stop_rgba(0.45, bg[0], bg[1], bg[2], 0.34);
                lg.add_color_stop_rgba(1.0, bg[0], bg[1], bg[2], 0.64);
            } else {
                lg.add_color_stop_rgba(0.0, bg[0], bg[1], bg[2], 0.0);
                lg.add_color_stop_rgba(1.0, bg[0], bg[1], bg[2], 0.22);
            }
            let _ = ccr.set_source(&lg);
            ccr.rectangle(0.0, hf - scrim_h, wf, scrim_h);
            let _ = ccr.fill();
            bg_with_scrim = Some(comb);
        }

        let bloom_h = ((height as f64 * 0.32) as i32).max(32);
        let bloom_surf = ImageSurface::create(Format::ARgb32, width.max(1), bloom_h).unwrap();
        if let Ok(bcr) = Context::new(&bloom_surf) {
            let blg = LinearGradient::new(0.0, bloom_h as f64, 0.0, 0.0);
            blg.add_color_stop_rgba(0.0, bar_accent[0], bar_accent[1], bar_accent[2], 1.0);
            blg.add_color_stop_rgba(0.48, mid_mix[0], mid_mix[1], mid_mix[2], 0.42);
            blg.add_color_stop_rgba(1.0, bar_secondary[0], bar_secondary[1], bar_secondary[2], 0.0);
            let _ = bcr.set_source(&blg);
            let _ = bcr.paint();
        }

        let halo_r = ((width as f64 * 0.25).min(240.0) as i32).max(64);
        let halo_d = halo_r * 2;
        let halo_surf = ImageSurface::create(Format::ARgb32, halo_d, halo_d).unwrap();
        if let Ok(hcr) = Context::new(&halo_surf) {
            let hr = halo_r as f64;
            let hrg = RadialGradient::new(hr, hr, 0.0, hr, hr, hr);
            hrg.add_color_stop_rgba(0.0, bar_accent[0], bar_accent[1], bar_accent[2], 1.0);
            hrg.add_color_stop_rgba(1.0, bar_accent[0], bar_accent[1], bar_accent[2], 0.0);
            let _ = hcr.set_source(&hrg);
            let _ = hcr.paint();
        }

        self.caches = Some(RenderCaches {
            key,
            bg_with_scrim,
            bloom_surf,
            halo_surf,
            layer_colors: [mix_rgba(deep_accent, bar_accent, 0.42), bar_accent],
            bar_accent,
            bar_secondary,
            mid_mix,
            crest_color,
        });
    }

    fn request_album_art(&mut self, art_url: &str) {
        let clean = art_url.trim();
        if clean == self.art_requested_url {
            return;
        }
        self.art_requested_url = clean.to_string();
        if clean.is_empty() {
            if let Ok(mut g) = self.art_shared.lock() {
                g.0.clear();
                g.1 = None;
            }
            return;
        }
        let target = clean.to_string();
        let shared = Arc::clone(&self.art_shared);
        std::thread::spawn(move || {
            let surf = load_art_surface_async(&target);
            if let Ok(mut g) = shared.lock() {
                g.0 = target;
                g.1 = surf;
            }
        });
    }

    fn spatial_blur(values: &[f64], passes: usize) -> Vec<f64> {
        let n = values.len();
        if n <= 2 || passes == 0 {
            return values.to_vec();
        }
        let mut cur = values.to_vec();
        let mut nxt = vec![0.0; n];
        for _ in 0..passes {
            nxt[0] = 0.72 * cur[0] + 0.28 * cur[1];
            for i in 1..n - 1 {
                nxt[i] = 0.24 * cur[i - 1] + 0.52 * cur[i] + 0.24 * cur[i + 1];
            }
            nxt[n - 1] = 0.28 * cur[n - 2] + 0.72 * cur[n - 1];
            std::mem::swap(&mut cur, &mut nxt);
        }
        cur
    }

    fn apply_monstercat(targets: &[f64], factor: f64, waves: bool) -> Vec<f64> {
        let n = targets.len();
        if n <= 1 || factor <= 0.0 {
            return targets.to_vec();
        }
        let mut out = targets.to_vec();
        if waves {
            for z in 0..n {
                let val = out[z] / 1.25;
                out[z] = val;
                for m in (0..z).rev() {
                    let de = (z - m) as f64;
                    out[m] = out[m].max(val - 0.04 * de * de);
                }
                for m in z + 1..n {
                    let de = (m - z) as f64;
                    out[m] = out[m].max(val - 0.04 * de * de);
                }
            }
        } else {
            let base = (factor * 1.5).max(1.1);
            let decay = 1.0 / base;
            for i in 1..n {
                out[i] = out[i].max(out[i - 1] * decay);
            }
            for i in (0..n - 1).rev() {
                out[i] = out[i].max(out[i + 1] * decay);
            }
        }
        out
    }

    fn update_wave_layers(&mut self, dt: f64, raw_targets: &[f64], smooth_targets: &[f64]) {
        let n = self.bar_count;
        if n == 0 {
            return;
        }
        let blended: Vec<f64> = (0..n)
            .map(|i| 0.35 * raw_targets[i] + 0.65 * smooth_targets[i])
            .collect();
        let blur1 = Self::spatial_blur(&blended, 1);
        let blur4 = Self::spatial_blur(&blur1, 3);

        let low_end = (n / 4).max(1);
        let high_lo = (n / 2).max(1);
        let sub_avg = blended[..low_end].iter().sum::<f64>() / low_end as f64;
        let total_avg = blended.iter().sum::<f64>() / n as f64;

        let raw_total = raw_targets.iter().sum::<f64>() / n as f64;
        let raw_high = raw_targets[high_lo..].iter().sum::<f64>() / (n - high_lo).max(1) as f64;

        let base_rate = 1.0 - (-dt * if raw_total > self.energy_baseline { 4.5 } else { 3.0 }).exp();
        self.energy_baseline += (raw_total - self.energy_baseline) * base_rate;
        let onset = ((raw_total - self.energy_baseline).max(0.0) * 2.4
            + (raw_high - self.energy_baseline).max(0.0) * 0.9)
            .min(1.0);
        let tr_rate = 1.0 - (-dt * if onset > self.transient_energy { 38.0 } else { 10.0 }).exp();
        self.transient_energy += (onset - self.transient_energy) * tr_rate;

        self.idle_phase = (self.idle_phase + dt * 0.75) % (TAU * 100.0);
        let layer_scalars = [sub_avg, total_avg];

        for (idx, spec) in WAVE_SPECS.iter().enumerate() {
            let e_target = layer_scalars[idx];
            let e_rate = 1.0
                - (-dt
                    * if e_target > self.layer_energy[idx] {
                        spec.attack
                    } else {
                        spec.release
                    })
                .exp();
            self.layer_energy[idx] += (e_target - self.layer_energy[idx]) * e_rate;

            let denom = (n - 1).max(1) as f64;
            for i in 0..n {
                let u = i as f64 / denom;
                let mut target = if idx == 0 {
                    let arch = (-((u - 0.22) / 0.38).powi(2)).exp();
                    0.56 * blur4[i] * (0.50 + 0.70 * arch) + 0.44 * sub_avg * (0.60 + 0.40 * arch)
                } else {
                    0.90 * blur1[i] + 0.10 * total_avg
                };
                target = target.clamp(0.0, 1.0);
                let cur = self.layer_bands[idx][i];
                let rate = if target > cur { spec.attack } else { spec.release };
                let step = 1.0 - (-dt * rate).exp();
                self.layer_bands[idx][i] = cur + (target - cur) * step;
            }
        }

        let flash_target = (self.transient_energy * 0.85 + (self.bass_energy - 0.30).max(0.0) * 0.75).min(1.0);
        let flash_rate = if flash_target > self.beat_flash { 26.0 } else { 7.5 };
        self.beat_flash += (flash_target - self.beat_flash) * (1.0 - (-dt.min(0.05) * flash_rate).exp());
    }

    fn sample_bands(bands: &[f64], u: f64) -> f64 {
        let n = bands.len();
        if n == 0 {
            return 0.0;
        }
        if n == 1 {
            return bands[0];
        }
        let pos = u.clamp(0.0, 1.0) * (n - 1) as f64;
        let a = pos as usize;
        let b = (a + 1).min(n - 1);
        let t = pos - a as f64;
        let mu = (1.0 - (t * PI).cos()) * 0.5;
        bands[a] * (1.0 - mu) + bands[b] * mu
    }

    fn build_wave_points(&self, layer_idx: usize, width: f64, baseline: f64, h_scale: f64) -> (Vec<(f64, f64)>, f64) {
        let spec = &WAVE_SPECS[layer_idx];
        let bands = &self.layer_bands[layer_idx];
        let energy = self.layer_energy[layer_idx];
        let layer_base = baseline;
        let top_limit = baseline - 500.0 * h_scale;
        let max_y = layer_base + 4.0 * h_scale;
        let idle_weight = (1.0 - energy * 5.0).max(0.0);

        let mut points = Vec::with_capacity(WAVE_SAMPLES);
        for i in 0..WAVE_SAMPLES {
            let u = i as f64 / (WAVE_SAMPLES - 1) as f64;
            let band = Self::sample_bands(bands, u);
            let edge_env = 0.28 + 0.72 * (PI * u).sin().max(0.0).powf(0.35);
            let gentle_breath = idle_weight
                * (u * 3.0 * PI + self.idle_phase + layer_idx as f64 * 1.1).sin()
                * 5.5
                * h_scale;
            let lift = band * spec.lift * h_scale;
            let rest_lift = (14.0 + 8.0 * energy) * h_scale;
            let y = (layer_base - edge_env * (rest_lift + lift) - gentle_breath)
                .clamp(top_limit, max_y);
            points.push((u * width, y));
        }
        (points, layer_base + 4.0 * h_scale)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_vis(
        &mut self,
        cr: &Context,
        text: &str,
        x: f64,
        y: f64,
        size: f64,
        color: Option<Rgba>,
        alpha: f64,
        align: &str,
        width: Option<f64>,
        bold: bool,
        backdrop: bool,
    ) -> (f64, f64) {
        let base_c = color.unwrap_or_else(|| self.base.theme.text_primary_color(1.0));
        let final_c = with_alpha(base_c, alpha * self.fade_in);
        let family = if size >= 20.0 { FONT_SANS } else { FONT_MONO };
        let w = if bold { Weight::Bold } else { Weight::Normal };
        self.base.draw_text(
            cr, text, x, y, family, size, final_c, align, w, false, width, true, backdrop, 0.74,
        )
    }
}

impl ScreensaverMode for VisualizerMode {
    fn target_fps(&self) -> u32 {
        self.target_fps
    }

    fn on_resize(&mut self, width: i32, height: i32) {
        if width > 0 && height > 0 && (width != self.width || height != self.height) {
            self.width = width;
            self.height = height;
            self.invalidate_caches();
        }
        if let Some(ref mut fb) = self.fallback_mode {
            fb.on_resize(width, height);
        }
    }

    fn update(&mut self, dt: f64, metrics: Option<&SystemMetrics>, media: Option<&MediaInfo>) {
        let dt = dt.max(0.0);
        self.base.update_base(dt);
        self.media_info = media.cloned().or_else(|| self.mpris.poll(false));
        let playing = self.media_info.as_ref().is_some_and(|m| m.is_playing);
        self.mpris.update_spectrum(dt, playing);
        self.signal_active = self.mpris.has_signal();
        self.idle_time = if self.signal_active || playing {
            0.0
        } else {
            self.idle_time + dt
        };
        self.target_fps = if self.signal_active || playing { 60 } else { 30 };
        self.fade_in = (self.fade_in + dt * 1.8).min(1.0);

        let has_media = self
            .media_info
            .as_ref()
            .is_some_and(|m| !m.title.is_empty() && (playing || !self.signal_active));
        let art_url = if has_media {
            self.media_info
                .as_ref()
                .map(|m| m.art_url.clone())
                .unwrap_or_default()
        } else {
            String::new()
        };
        self.request_album_art(&art_url);

        let mut raw_targets = vec![0.0; self.bar_count];
        let raw_len = self.mpris.bands().len();
        if self.signal_active && raw_len > 0 {
            let raw = self.mpris.bands();
            for i in 0..self.bar_count.min(raw_len) {
                let v = raw[i];
                let s = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
                raw_targets[i] = s.powf(0.90);
            }
        }

        let (targets, g_mod) = if self.smoothing_mode == "cava" {
            let t = if raw_len >= self.bar_count && self.monstercat > 0.0 {
                Self::apply_monstercat(&raw_targets, self.monstercat, self.waves)
            } else {
                raw_targets.clone()
            };
            (t, Some((self.gravity / 100.0) * 5.2))
        } else {
            (raw_targets.clone(), None)
        };

        for i in 0..self.bar_count {
            let target = targets[i];
            let current = self.smooth_bands[i];
            if let Some(gm) = g_mod {
                if target >= current {
                    self.smooth_bands[i] = target;
                    self.cava_peak[i] = target;
                    self.cava_fall[i] = 0.0;
                } else {
                    self.cava_fall[i] += dt;
                    let tf = self.cava_fall[i];
                    let falloff = self.cava_peak[i] * (1.0 - gm * tf * tf).max(0.0);
                    self.smooth_bands[i] = target.max(falloff);
                }
                let val = self.smooth_bands[i];
                if val >= self.peak_bands[i] {
                    self.peak_bands[i] = val;
                    self.cava_peak_cap[i] = val;
                    self.peak_cap_fall[i] = 0.0;
                    self.peak_holds[i] = 0.12;
                } else {
                    self.peak_cap_fall[i] += dt;
                    let hang = self.peak_holds[i];
                    if self.peak_cap_fall[i] > hang {
                        let tc = self.peak_cap_fall[i] - hang;
                        let cap_f = self.cava_peak_cap[i] * (1.0 - (gm * 0.55) * tc * tc).max(0.0);
                        self.peak_bands[i] = val.max(cap_f);
                    }
                }
            } else {
                let rate = if target > current { 36.0 } else { 7.0 };
                self.smooth_bands[i] += (target - current) * (1.0 - (-dt * rate).exp());
                let val = self.smooth_bands[i];
                if val >= self.peak_bands[i] {
                    self.peak_bands[i] = val;
                    self.peak_holds[i] = 0.22;
                } else {
                    let falling = (dt - self.peak_holds[i]).max(0.0);
                    self.peak_holds[i] = (self.peak_holds[i] - dt).max(0.0);
                    self.peak_bands[i] = val.max(self.peak_bands[i] - falling * 0.55);
                }
            }
        }

        let e1 = self.bar_count / 3;
        let e2 = 2 * self.bar_count / 3;
        self.bass_energy = self.smooth_bands[..e1.max(1)].iter().sum::<f64>() / e1.max(1) as f64;
        self.mid_energy = self.smooth_bands[e1..e2.max(e1 + 1)].iter().sum::<f64>()
            / (e2.max(e1 + 1) - e1) as f64;
        self.treble_energy = self.smooth_bands[e2..].iter().sum::<f64>()
            / (self.bar_count - e2).max(1) as f64;

        let smooth_clone = self.smooth_bands.clone();
        self.update_wave_layers(dt, &raw_targets, &smooth_clone);

        if self.idle_time >= 1.2 && !playing && !self.signal_active
            && let Some(ref mut fb) = self.fallback_mode
        {
            fb.update(dt, metrics, self.media_info.as_ref());
        }
    }

    fn update_theme(&mut self, theme: &ThemePalette) {
        self.base.update_theme(theme);
        self.invalidate_caches();
        if let Some(ref mut fb) = self.fallback_mode {
            fb.update_theme(theme);
        }
    }

    fn update_config(&mut self, config: &Config) {
        self.base.update_config(config);
        if let Some(ref mut fb) = self.fallback_mode {
            fb.update_config(config);
        }
    }

    fn close(&mut self) {
        self.invalidate_caches();
        if let Ok(mut g) = self.art_shared.lock() {
            g.0.clear();
            g.1 = None;
        }
        if let Some(ref mut fb) = self.fallback_mode {
            fb.close();
        }
    }

    fn render(&mut self, cr: &Context, width: i32, height: i32, scale: f64) {
        let playing = self.media_info.as_ref().is_some_and(|m| m.is_playing);
        if self.idle_time >= 1.2 && !playing && !self.signal_active
            && let Some(ref mut fb) = self.fallback_mode
        {
            fb.render(cr, width, height, scale);
            return;
        }
        if width <= 0 || height <= 0 {
            return;
        }
        self.ensure_caches(width, height);
        let (wf, hf) = (width as f64, height as f64);

        if let Some(ref bg) = self.caches.as_ref().unwrap().bg_with_scrim {
            let _ = cr.save();
            cr.set_operator(Operator::Source);
            let _ = cr.set_source_surface(bg, 0.0, 0.0);
            let _ = cr.paint();
            let _ = cr.restore();
        } else {
            self.base.clear_background(cr, width, height);
        }

        let ui = (wf / 1600.0).min(hf / 1000.0).clamp(0.5, 1.5);
        let h_scale = (hf / 1000.0).max(0.32);
        let fade = if self.base.theme.is_dark {
            self.base.luminance_factor
        } else {
            1.0
        };
        let opacity = self.fade_in * fade;

        let (bar_accent, bar_secondary, mid_mix, crest_color, layer_colors, bloom_surf, halo_surf) = {
            let c = self.caches.as_ref().unwrap();
            (
                c.bar_accent,
                c.bar_secondary,
                c.mid_mix,
                c.crest_color,
                c.layer_colors,
                c.bloom_surf.clone(),
                c.halo_surf.clone(),
            )
        };

        let _ = cr.save();
        cr.set_antialias(Antialias::Fast);

        // Bottom glow
        let bloom_h = bloom_surf.height() as f64;
        let glow_alpha = ((0.09 + self.bass_energy * 0.16 + self.beat_flash * 0.10) * opacity).min(0.45);
        if glow_alpha > 0.005 {
            let _ = cr.set_source_surface(&bloom_surf, 0.0, hf - bloom_h);
            let _ = cr.paint_with_alpha(glow_alpha);
        }

        // Stardust
        if self.base.config.visualizer_particles {
            let r_scale = h_scale.max(0.75);
            let a = (0.12 + self.treble_energy * 0.08) * opacity;
            cr.set_source_rgba(bar_secondary[0], bar_secondary[1], bar_secondary[2], a);
            for &(x, y, r, phase) in &self.stardust {
                let px = (x * wf + (self.base.time * 0.12 + phase).sin() * 20.0).rem_euclid(wf.max(1.0));
                let py = (y * hf * 0.68 - self.base.time * (2.2 + r * 1.4)).rem_euclid((hf * 0.68).max(1.0));
                cr.new_sub_path();
                cr.arc(px, py, r * r_scale, 0.0, TAU);
            }
            let _ = cr.fill();
        }

        // Spectrum pillars
        let display_bars = self.bar_count.max(64);
        let slot_w = wf / display_bars as f64;
        let bar_w = (slot_w * 0.44).max(2.0);
        let max_bar_h = 340.0 * h_scale;
        let cap_h = (3.6 * h_scale).max(2.5);
        let base_floor = 6.0 * h_scale;

        for i in 0..display_bars {
            let u = (i as f64 + 0.5) / display_bars as f64;
            let val = Self::sample_bands(&self.smooth_bands, u);
            let peak = Self::sample_bands(&self.peak_bands, u);
            let edge_env = 0.42 + 0.58 * (PI * u).sin().max(0.0).powf(0.30);
            let bar_h = base_floor + val * max_bar_h * edge_env;
            let peak_h = base_floor + peak * max_bar_h * edge_env;
            let bx = i as f64 * slot_w + (slot_w - bar_w) * 0.5;
            let top_y = hf - bar_h;
            let col = mix_rgba(bar_accent, bar_secondary, u);

            if val > 0.015 || self.signal_active {
                let body_a = (0.10 + 0.22 * val) * opacity;
                cr.set_source_rgba(col[0], col[1], col[2], body_a);
                cr.rectangle(bx, top_y, bar_w, bar_h + 1.0);
                let _ = cr.fill();

                if val > 0.06 {
                    let tip_col = mix_rgba(col, crest_color, 0.36);
                    let tip_a = ((0.22 + 0.52 * val) * opacity).min(0.84);
                    let tip_h = bar_h.min((5.5 * h_scale).max(3.0));
                    cr.set_source_rgba(tip_col[0], tip_col[1], tip_col[2], tip_a);
                    cr.rectangle(bx, top_y, bar_w, tip_h);
                    let _ = cr.fill();
                }
            }
            if peak > 0.03 {
                let py = (hf - peak_h - cap_h * 1.5).min(hf - cap_h - 1.0);
                let cap_a = ((0.30 + 0.62 * peak) * opacity).min(0.92);
                let cap_col = mix_rgba(col, crest_color, 0.58);
                cr.set_source_rgba(cap_col[0], cap_col[1], cap_col[2], cap_a);
                cr.rectangle(bx, py, bar_w, cap_h);
                let _ = cr.fill();
            }
        }

        // Waves
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        let mut hero_points = None;
        for (idx, spec) in WAVE_SPECS.iter().enumerate() {
            let (points, layer_base) = self.build_wave_points(idx, wf, hf, h_scale);
            if idx == 1 {
                hero_points = Some(points.clone());
            }
            let energy = self.layer_energy[idx];
            let color = layer_colors[idx];
            let fill_top = (spec.fill_alpha.0 + spec.fill_alpha.1 * energy) * opacity;
            let stroke_a = (spec.stroke_alpha.0 + spec.stroke_alpha.1 * energy) * opacity;

            smooth_path(cr, &points, false);
            let top_curve = cr.copy_path().ok();

            cr.line_to(wf, layer_base);
            cr.line_to(0.0, layer_base);
            cr.close_path();
            let fc = if idx == 1 { mid_mix } else { color };
            cr.set_source_rgba(fc[0], fc[1], fc[2], fill_top);
            let _ = cr.fill();

            if let Some(ref tc) = top_curve {
                cr.new_path();
                cr.append_path(tc);
                if spec.glow_width > 0.0 {
                    let gmult = 0.72 + 0.60 * energy + 0.30 * self.beat_flash;
                    cr.set_source_rgba(bar_accent[0], bar_accent[1], bar_accent[2], (0.18 * opacity * gmult).min(0.36));
                    cr.set_line_width(spec.glow_width * h_scale.max(0.75));
                    let _ = cr.stroke_preserve();
                }
                if idx == 1 {
                    cr.set_source_rgba(mid_mix[0], mid_mix[1], mid_mix[2], stroke_a);
                    cr.set_line_width(spec.stroke_width * h_scale.max(0.75));
                    let _ = cr.stroke_preserve();
                    cr.set_source_rgba(crest_color[0], crest_color[1], crest_color[2], (0.38 + 0.38 * energy) * opacity);
                    cr.set_line_width((1.2 * h_scale).max(0.9));
                    let _ = cr.stroke();
                } else {
                    cr.set_source_rgba(color[0], color[1], color[2], stroke_a);
                    cr.set_line_width(spec.stroke_width * h_scale.max(0.75));
                    let _ = cr.stroke();
                }
            }
        }

        if self.base.config.visualizer_mirrored
            && let Some(ref hpts) = hero_points
        {
            let shelf_h = (28.0 * h_scale).max(16.0);
            let shelf_top = hf - shelf_h;
            let refl: Vec<(f64, f64)> = hpts
                .iter()
                .map(|&(x, y)| (x, hf.min(shelf_top + (hf - y).max(0.0) * 0.12)))
                .collect();
            smooth_path(cr, &refl, false);
            cr.line_to(wf, hf + 2.0);
            cr.line_to(0.0, hf + 2.0);
            cr.close_path();
            cr.set_source_rgba(bar_secondary[0], bar_secondary[1], bar_secondary[2], (0.11 + 0.13 * self.bass_energy) * opacity);
            let _ = cr.fill();

            let edge_a = ((0.32 + 0.32 * self.bass_energy + 0.16 * self.beat_flash) * opacity).min(0.85);
            let ec = mix_rgba(bar_accent, crest_color, 0.35);
            cr.set_source_rgba(ec[0], ec[1], ec[2], edge_a);
            cr.set_line_width((2.0 * h_scale).max(1.4));
            cr.move_to(0.0, hf - 1.0);
            cr.line_to(wf, hf - 1.0);
            let _ = cr.stroke();
        }
        let _ = cr.restore();

        // Header & Stage
        let accent = self.base.theme.text_accent_color(1.0);
        let secondary = self.base.theme.text_secondary_accent_color(1.0);
        let muted = self.base.theme.text_muted_color(1.0);
        let drift_x = (self.base.burn_x + self.base.jitter_x) * 0.14 * ui;
        let drift_y = (self.base.burn_y + self.base.jitter_y) * 0.14 * ui;
        let margin_x = (64.0 * ui).max(28.0);
        let top_y = (52.0 * ui).max(26.0) + drift_y * 0.5;

        self.draw_text_vis(cr, "AURORA FLOW", margin_x + drift_x * 0.5, top_y, (14.0 * ui).max(10.0), Some(accent), fade, "left", None, true, true);

        let status = if self.signal_active {
            "LIVE AUDIO"
        } else if playing {
            "SILENT PASSAGE"
        } else if self.media_info.as_ref().is_some_and(|m| !m.title.is_empty()) {
            "PAUSED"
        } else {
            "LISTENING"
        };
        let font_sz = (11.0 * ui).max(9.0);
        let skey = ("status".into(), status.into(), (font_sz * 100.0) as i32);
        let (status_w, status_h) = if let Some(&v) = self.measure_cache.get(&skey) {
            v
        } else {
            let v = self.base.measure_text(cr, status, FONT_MONO, font_sz, Weight::Normal, None);
            if self.measure_cache.len() > 32 {
                self.measure_cache.clear();
            }
            self.measure_cache.insert(skey, v);
            v
        };
        let (pad_x, pad_y, dot_gap) = (11.0 * ui, 4.5 * ui, 12.0 * ui);
        let pill_w = pad_x * 2.0 + dot_gap + status_w;
        let pill_h = (status_h + pad_y * 2.0).max(20.0 * ui);
        let right_edge = wf - margin_x + drift_x * 0.5;
        let pill_x = right_edge + pad_x - pill_w;
        self.base.draw_glass_box(cr, pill_x, top_y - pill_h * 0.5, pill_w, pill_h, (pill_h * 0.48).min(10.0), 0.72 * opacity, 0.22);
        let dot_r = (3.2 * ui + self.bass_energy * 1.1 * ui).max(2.2);
        cr.new_path();
        cr.arc(pill_x + pad_x + 3.0 * ui, top_y, dot_r, 0.0, TAU);
        let dot_a = ((0.72 + 0.24 * (self.base.time * 2.2).sin() + self.bass_energy * 0.14) * opacity).min(1.0);
        cr.set_source_rgba(bar_accent[0], bar_accent[1], bar_accent[2], dot_a);
        let _ = cr.fill();
        self.draw_text_vis(cr, status, right_edge, top_y, font_sz, Some(muted), fade, "right", None, false, false);

        let has_media = self.media_info.as_ref().is_some_and(|m| !m.title.is_empty() && (playing || !self.signal_active));
        let (player, title, subtitle) = if has_media {
            let m = self.media_info.as_ref().unwrap();
            let pl = if m.player.is_empty() { "Media player" } else { m.player.as_str() };
            let sub = [m.artist.as_str(), m.album.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("  ·  ");
            (pl.to_string(), m.title.clone(), sub)
        } else {
            (
                "DESKTOP AUDIO".into(),
                if self.signal_active { "Your sound, in motion" } else { "Ready when you are" }.into(),
                if self.signal_active { "Listening to your desktop audio" } else { "Play something to bring the waves to life" }.into(),
            )
        };

        let bounce = if self.base.config.visualizer_bass_bounce {
            (self.bass_energy * 6.0 + self.beat_flash * 3.0) * ui
        } else {
            0.0
        };
        let cx = wf * 0.5 + drift_x;
        let card_top = (top_y + 30.0 * ui).max(hf * 0.12) - bounce * 0.4;
        let max_card_w = (wf * 0.86).min(880.0 * ui).max(300.0);
        let card_h = 196.0 * ui;
        let poster_pad = 16.0 * ui;
        let poster_size = card_h - poster_pad * 2.0;
        let text_gap = 26.0 * ui;
        let text_left_offset = poster_pad + poster_size + text_gap;
        let text_max_w = (max_card_w - text_left_offset - 28.0 * ui).max(120.0);
        let sub_pt = (14.5 * ui).max(9.5);
        let player_pt = (10.5 * ui).max(8.5);

        let ckey = (title.clone(), subtitle.clone(), (text_max_w * 10.0) as i32, (ui * 1000.0) as i32);
        let (title_pt, title_w, sub_w) = if let Some(&v) = self.card_layout_cache.get(&ckey) {
            v
        } else {
            let t_pt = self.base.fit_font_size(cr, &title, FONT_SANS, (28.0 * ui).max(15.0), (16.0 * ui).max(12.0), text_max_w, Weight::Bold);
            let (tw, _) = self.base.measure_text(cr, &title, FONT_SANS, t_pt, Weight::Bold, Some(text_max_w));
            let (sw, _) = if !subtitle.is_empty() {
                self.base.measure_text(cr, &subtitle, FONT_MONO, sub_pt, Weight::Normal, Some(text_max_w))
            } else {
                (0.0, 0.0)
            };
            let v = (t_pt, tw, sw);
            if self.card_layout_cache.len() > 32 {
                self.card_layout_cache.clear();
            }
            self.card_layout_cache.insert(ckey, v);
            v
        };

        let desired_w = text_left_offset + title_w.max(sub_w) + 34.0 * ui;
        let card_w = desired_w.max(max_card_w.min(540.0 * ui)).min(max_card_w);
        let card_x = cx - card_w * 0.5;
        let text_x = card_x + text_left_offset;
        let actual_text_w = (card_x + card_w - text_x - 24.0 * ui).max(100.0);

        if self.base.config.visualizer_radial_core {
            let stage_cy = card_top + card_h * 0.5;
            let hw = halo_surf.width() as f64;
            let hh = halo_surf.height() as f64;
            let halo_a = (0.05 + 0.09 * self.bass_energy) * opacity;
            let _ = cr.set_source_surface(&halo_surf, cx - hw * 0.5, stage_cy - hh * 0.5);
            let _ = cr.paint_with_alpha(halo_a);
        }

        self.base.draw_glass_box(
            cr,
            card_x,
            card_top,
            card_w,
            card_h,
            (18.0 * ui).min(card_h * 0.22),
            0.74 * opacity,
            0.22 + 0.14 * self.beat_flash,
        );

        // Poster
        let px = card_x + poster_pad;
        let py = card_top + poster_pad;
        let radius = (14.0 * ui).min(poster_size * 0.18);
        let decoded = self.art_shared.lock().ok().and_then(|g| {
            if g.0 == self.art_surface_cache.0 {
                None
            } else {
                Some((g.0.clone(), g.1.clone()))
            }
        });
        if let Some((url, maybe_art)) = decoded {
            let surf = maybe_art.and_then(|a| {
                cairo::ImageSurface::create_for_data(
                    a.data,
                    cairo::Format::ARgb32,
                    a.w,
                    a.h,
                    a.stride,
                )
                .ok()
            });
            self.art_surface_cache = (url, surf);
        }
        let art_surf = if self.art_requested_url.is_empty() {
            None
        } else {
            self.art_surface_cache.1.clone()
        };
        let _ = cr.save();
        self.base.draw_rounded_rect(cr, px, py, poster_size, poster_size, radius);
        cr.clip();
        if let Some(ref art) = art_surf {
            let (sw, sh) = (art.width() as f64, art.height() as f64);
            if sw > 0.0 && sh > 0.0 {
                let _ = cr.save();
                cr.translate(px, py);
                cr.scale(poster_size / sw, poster_size / sh);
                let _ = cr.set_source_surface(art, 0.0, 0.0);
                cr.source().set_filter(Filter::Bilinear);
                let _ = cr.paint_with_alpha(opacity);
                let _ = cr.restore();
            }
        } else {
            let bg = self.base.theme.surface;
            cr.set_source_rgba(bg[0], bg[1], bg[2], 0.85 * opacity);
            let _ = cr.paint();
            let (pcx, pcy) = (px + poster_size * 0.5, py + poster_size * 0.5);
            let g = RadialGradient::new(pcx, pcy, 0.0, pcx, pcy, poster_size * 0.58);
            g.add_color_stop_rgba(0.0, bar_accent[0], bar_accent[1], bar_accent[2], (0.20 + 0.18 * self.bass_energy) * opacity);
            g.add_color_stop_rgba(1.0, bar_secondary[0], bar_secondary[1], bar_secondary[2], 0.0);
            let _ = cr.set_source(&g);
            let _ = cr.paint();
            for (rf, ra) in [(0.38, 0.24), (0.26, 0.34), (0.14, 0.45)] {
                cr.new_path();
                cr.arc(pcx, pcy, poster_size * rf, 0.0, TAU);
                cr.set_source_rgba(bar_accent[0], bar_accent[1], bar_accent[2], (ra + 0.15 * self.bass_energy) * opacity);
                cr.set_line_width((1.4 * ui).max(1.0));
                let _ = cr.stroke();
            }
            cr.new_path();
            cr.arc(pcx, pcy, (poster_size * 0.055).max(3.0), 0.0, TAU);
            cr.set_source_rgba(bar_secondary[0], bar_secondary[1], bar_secondary[2], 0.85 * opacity);
            let _ = cr.fill();
        }
        let _ = cr.restore();

        self.base.draw_rounded_rect(cr, px, py, poster_size, poster_size, radius);
        let bc = self.base.theme.card_border_color(1.0);
        cr.set_source_rgba(bc[0], bc[1], bc[2], (0.30 + 0.16 * self.beat_flash) * opacity);
        cr.set_line_width(1.0);
        let _ = cr.stroke();

        let p_up = player.to_uppercase();
        if !subtitle.is_empty() {
            self.draw_text_vis(cr, &p_up, text_x, card_top + 52.0 * ui, player_pt, Some(secondary), fade, "left", Some(actual_text_w), false, false);
            self.draw_text_vis(cr, &title, text_x, card_top + 98.0 * ui, title_pt, None, fade, "left", Some(actual_text_w), true, false);
            self.draw_text_vis(cr, &subtitle, text_x, card_top + 142.0 * ui, sub_pt, Some(muted), fade, "left", Some(actual_text_w), false, false);
        } else {
            self.draw_text_vis(cr, &p_up, text_x, card_top + 68.0 * ui, player_pt, Some(secondary), fade, "left", Some(actual_text_w), false, false);
            self.draw_text_vis(cr, &title, text_x, card_top + 114.0 * ui, title_pt, None, fade, "left", Some(actual_text_w), true, false);
        }

        // Dock
        let dock_y = card_top + card_h + 12.0 * ui;
        let dock_h = 44.0 * ui;
        self.base.draw_glass_box(cr, card_x, dock_y, card_w, dock_h, (13.0 * ui).min(dock_h * 0.34), 0.70 * opacity, 0.20);
        let pad_in = 22.0 * ui;
        let col_gap = 22.0 * ui;
        let col_w = (card_w - pad_in * 2.0 - col_gap * 2.0) / 3.0;
        let label_pt = (9.5 * ui).max(8.0);
        let label_area = (42.0 * ui).max(32.0);
        let track_y = dock_y + dock_h * 0.5;
        let items = [
            ("LOW", self.bass_energy, bar_accent),
            ("MID", self.mid_energy, mid_mix),
            ("HIGH", self.treble_energy, bar_secondary),
        ];
        for (i, (nm, en, col)) in items.iter().enumerate() {
            let sx = card_x + pad_in + i as f64 * (col_w + col_gap);
            self.draw_text_vis(cr, nm, sx, track_y, label_pt, Some(muted), fade * 0.95, "left", None, false, false);
            let bar_x = sx + label_area;
            let bar_len = (col_w - label_area).max(16.0);
            cr.set_line_cap(cairo::LineCap::Round);
            cr.set_line_width((3.6 * ui).max(2.5));
            cr.move_to(bar_x, track_y);
            cr.line_to(bar_x + bar_len, track_y);
            let tc = self.base.theme.track_arc_color(opacity);
            cr.set_source_rgba(tc[0], tc[1], tc[2], tc[3]);
            let _ = cr.stroke();
            if *en > 0.008 {
                cr.move_to(bar_x, track_y);
                cr.line_to(bar_x + bar_len * en.min(1.0), track_y);
                cr.set_source_rgba(col[0], col[1], col[2], 0.90 * opacity);
                let _ = cr.stroke();
            }
        }
    }
}
