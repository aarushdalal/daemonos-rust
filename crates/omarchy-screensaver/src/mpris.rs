use crate::audio::AudioEngine;
use omarchy_core::dbus::query_mpris_active;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct MediaInfo {
    pub player: String,
    pub status: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub is_playing: bool,
    pub art_url: String,
    pub length_us: i64,
    pub position_us: i64,
}

pub struct MprisClient {
    pub bar_count: usize,
    pub audio: AudioEngine,
    last_poll: Option<Instant>,
    cached_info: Option<MediaInfo>,
    bands: Vec<f64>,
    peaks: Vec<f64>,
    peak_speeds: Vec<f64>,
    time: f64,
    has_audio_signal: bool,
}

impl MprisClient {
    pub fn new(bar_count: usize) -> Self {
        let mut audio = AudioEngine::new(bar_count);
        audio.start(Some(bar_count));
        Self {
            bar_count,
            audio,
            last_poll: None,
            cached_info: None,
            bands: vec![0.0; bar_count],
            peaks: vec![0.0; bar_count],
            peak_speeds: vec![0.0; bar_count],
            time: 0.0,
            has_audio_signal: false,
        }
    }

    pub fn poll(&mut self, force: bool) -> Option<MediaInfo> {
        let now = Instant::now();
        if !force
            && let Some(lp) = self.last_poll
            && now.duration_since(lp) < Duration::from_millis(150)
        {
            return self.cached_info.clone();
        }
        self.last_poll = Some(now);
        self.cached_info = query_mpris_active().map(|m| MediaInfo {
            player: m.player_name,
            status: m.status.clone(),
            title: m.title,
            artist: m.artist,
            album: m.album,
            is_playing: m.status.eq_ignore_ascii_case("playing"),
            art_url: m.art_url,
            length_us: m.length_us,
            position_us: m.position_us,
        });
        self.cached_info.clone()
    }

    pub fn update_spectrum(&mut self, dt: f64, is_playing: bool) -> &[f64] {
        self.time += dt;
        if self.audio.is_available() {
            let (live_bands, live_peaks, has_sig) = self.audio.get_spectrum(Some(self.bar_count));
            self.has_audio_signal = has_sig;
            if has_sig {
                self.bands = live_bands;
                self.peaks = live_peaks;
                return &self.bands;
            }
        }
        self.has_audio_signal = false;
        if is_playing {
            for i in 0..self.bar_count {
                self.bands[i] = (self.bands[i] * 0.88).max(0.01);
                self.peaks[i] = (self.peaks[i] - 1.5 * dt).max(0.0);
            }
        } else {
            let denom = (self.bar_count.saturating_sub(1)).max(1) as f64;
            for i in 0..self.bar_count {
                let rel = i as f64 / denom;
                let wave = (self.time * 1.2 + rel * std::f64::consts::PI).sin() * 0.015 + 0.035;
                self.bands[i] = wave.clamp(0.02, 0.06);
                self.peaks[i] = 0.0;
            }
        }
        &self.bands
    }

    pub fn has_signal(&self) -> bool {
        self.has_audio_signal
    }

    pub fn peaks(&self) -> &[f64] {
        &self.peaks
    }

    pub fn bands(&self) -> &[f64] {
        &self.bands
    }

    pub fn stop_audio(&mut self) {
        self.audio.stop();
    }
}

#[derive(Clone)]
pub struct DecodedArt {
    pub w: i32,
    pub h: i32,
    pub stride: i32,
    pub data: Vec<u8>,
}

pub fn load_art_surface_async(
    art_url: &str,
) -> Option<DecodedArt> {
    let raw_bytes: Vec<u8> = if let Some(path) = art_url.strip_prefix("file://") {
        std::fs::read(path).ok()?
    } else if art_url.starts_with('/') {
        std::fs::read(art_url).ok()?
    } else if art_url.starts_with("http://") || art_url.starts_with("https://") {
        let resp = ureq::get(art_url).timeout(Duration::from_secs(3)).call().ok()?;
        let mut buf = Vec::new();
        use std::io::Read;
        resp.into_reader().take(8 * 1024 * 1024).read_to_end(&mut buf).ok()?;
        buf
    } else {
        return None;
    };

    let img = image::load_from_memory(&raw_bytes).ok()?;
    let rgba = img
        .resize_to_fill(160, 160, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let (w, h) = (rgba.width() as i32, rgba.height() as i32);
    let stride = cairo::Format::ARgb32.stride_for_width(w as u32).ok()? as usize;
    let mut data = vec![0u8; stride * (h as usize)];
    for y in 0..(h as usize) {
        for x in 0..(w as usize) {
            let p = rgba.get_pixel(x as u32, y as u32).0;
            let a = p[3] as f32 / 255.0;
            let r = (p[0] as f32 * a) as u8;
            let g = (p[1] as f32 * a) as u8;
            let b = (p[2] as f32 * a) as u8;
            let off = y * stride + x * 4;
            data[off] = b;
            data[off + 1] = g;
            data[off + 2] = r;
            data[off + 3] = p[3];
        }
    }
    Some(DecodedArt {
        w,
        h,
        stride: stride as i32,
        data,
    })
}

pub fn push_deque(q: &mut VecDeque<f64>, val: f64, max_len: usize) {
    while q.len() >= max_len {
        q.pop_front();
    }
    q.push_back(val);
}
