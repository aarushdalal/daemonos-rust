use image::{DynamicImage, ImageFormat, RgbImage};
use omarchy_core::io::stat_sig;
use omarchy_core::paths;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

const DEFAULT_BLUR_RADIUS: f64 = 3.0;

thread_local! {
    static CAIRO_WP_CACHE: RefCell<HashMap<(u32, u32, i128), cairo::ImageSurface>> =
        RefCell::new(HashMap::new());
}

pub struct WallpaperManager {
    gl_bytes_cache: HashMap<(u32, u32, i128, bool), Vec<u8>>,
    cache_dir: PathBuf,
    lockscreen_blur_path: PathBuf,
}

static WALLPAPER_MANAGER: LazyLock<Mutex<WallpaperManager>> =
    LazyLock::new(|| Mutex::new(WallpaperManager::new()));

pub fn with_wallpaper_manager<R>(f: impl FnOnce(&mut WallpaperManager) -> R) -> R {
    let mut guard = WALLPAPER_MANAGER.lock().unwrap();
    f(&mut guard)
}

impl WallpaperManager {
    pub fn new() -> Self {
        let cache_dir = paths::xdg_cache_home().join("omarchy-screensaver");
        let _ = fs::create_dir_all(&cache_dir);
        let lockscreen_blur_path =
            paths::xdg_cache_home().join("omarchy/lockscreen/background-blur.png");
        Self {
            gl_bytes_cache: HashMap::new(),
            cache_dir,
            lockscreen_blur_path,
        }
    }

    pub fn get_wallpaper_path(&self) -> Option<PathBuf> {
        if let Ok(env_wp) = std::env::var("OMARCHY_WALLPAPER") {
            let p = PathBuf::from(env_wp);
            if p.exists() {
                return fs::canonicalize(p).ok();
            }
        }
        let candidates = [
            paths::omarchy_state_dir().join("current/background"),
            paths::home_dir().join(".current-wallpaper"),
            self.lockscreen_blur_path.clone(),
        ];
        for c in candidates {
            if c.exists() {
                return fs::canonicalize(c).ok();
            }
        }
        None
    }

    fn cache_path(&self, wp: &Path, width: u32, height: u32, mtime_ns: i128) -> PathBuf {
        let mut h = Sha256::new();
        h.update(
            format!(
                "{}:{}:{width}:{height}:r{DEFAULT_BLUR_RADIUS:.1}:lockscreen",
                wp.display(),
                mtime_ns
            )
            .as_bytes(),
        );
        let hex: String = h.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect();
        self.cache_dir
            .join(format!("blur_{width}x{height}_{hex}.png"))
    }

    pub fn ensure_blurred_wallpaper(&mut self, width: u32, height: u32) -> Option<PathBuf> {
        if width == 0 || height == 0 {
            return None;
        }
        let wp_path = self.get_wallpaper_path()?;
        if !wp_path.is_file() {
            return None;
        }
        let sig = stat_sig(&wp_path)?;

        if wp_path == self.lockscreen_blur_path && self.lockscreen_blur_path.is_file() && sig.size > 1000 {
            if let Ok((w, h)) = image::image_dimensions(&wp_path) {
                if w == width && h == height {
                    return Some(wp_path);
                }
                let cp = self.cache_path(&wp_path, width, height, sig.mtime_ns);
                if let Some(cs) = stat_sig(&cp)
                    && cs.size > 1000
                    && cs.mtime_ns >= sig.mtime_ns
                {
                    return Some(cp);
                }
                if let Ok(img) = image::open(&wp_path) {
                    let fitted = img.resize_to_fill(width, height, image::imageops::FilterType::Triangle);
                    let tmp = self.cache_dir.join(format!(".tmp.{}.png", std::process::id()));
                    if fitted.save_with_format(&tmp, ImageFormat::Png).is_ok()
                        && fs::rename(&tmp, &cp).is_ok()
                    {
                        return Some(cp);
                    }
                }
            }
        }

        let cp = self.cache_path(&wp_path, width, height, sig.mtime_ns);
        if let Some(cs) = stat_sig(&cp)
            && cs.size > 1000
            && cs.mtime_ns >= sig.mtime_ns
        {
            return Some(cp);
        }

        let render_w = width.min(1280).max(1);
        let render_h = ((height as f64) * (render_w as f64 / width as f64)).round().max(1.0) as u32;

        let raw = image::open(&wp_path).ok()?;
        let fitted = raw.resize_to_fill(render_w, render_h, image::imageops::FilterType::Triangle);
        let blurred = fast_blur_rgb(&fitted.to_rgb8(), DEFAULT_BLUR_RADIUS as f32);
        let final_img = if render_w == width && render_h == height {
            DynamicImage::ImageRgb8(blurred)
        } else {
            DynamicImage::ImageRgb8(blurred).resize_exact(
                width,
                height,
                image::imageops::FilterType::Triangle,
            )
        };
        let tmp = self.cache_dir.join(format!(".tmp.{}.png", std::process::id()));
        final_img.save_with_format(&tmp, ImageFormat::Png).ok()?;
        fs::rename(&tmp, &cp).ok()?;
        Some(cp)
    }

    pub fn get_cairo_surface(&mut self, width: u32, height: u32) -> Option<cairo::ImageSurface> {
        let wp_path = self.get_wallpaper_path()?;
        let mtime = stat_sig(&wp_path).map(|s| s.mtime_ns).unwrap_or(0);
        let key = (width, height, mtime);
        if let Some(surf) = CAIRO_WP_CACHE.with(|c| c.borrow().get(&key).cloned()) {
            return Some(surf);
        }
        let cp = self.ensure_blurred_wallpaper(width, height)?;
        let img = image::open(cp).ok()?.to_rgba8();
        let (w, h) = img.dimensions();
        let stride = cairo::Format::ARgb32.stride_for_width(w).ok()? as usize;
        let mut data = vec![0u8; stride * (h as usize)];
        for (y, row) in img.rows().enumerate() {
            let off = y * stride;
            for (x, p) in row.enumerate() {
                let i = off + x * 4;
                data[i] = p[2];
                data[i + 1] = p[1];
                data[i + 2] = p[0];
                data[i + 3] = 255;
            }
        }
        let surf = cairo::ImageSurface::create_for_data(
            data,
            cairo::Format::ARgb32,
            w as i32,
            h as i32,
            stride as i32,
        )
        .ok()?;
        CAIRO_WP_CACHE.with(|c| {
            let mut map = c.borrow_mut();
            if map.len() > 4 {
                map.clear();
            }
            map.insert(key, surf.clone());
        });
        Some(surf)
    }

    pub fn get_rgba_bytes(&mut self, width: u32, height: u32, flip_y: bool) -> Option<Vec<u8>> {
        let wp_path = self.get_wallpaper_path()?;
        let mtime = stat_sig(&wp_path).map(|s| s.mtime_ns).unwrap_or(0);
        let key = (width, height, mtime, flip_y);
        if let Some(b) = self.gl_bytes_cache.get(&key) {
            return Some(b.clone());
        }
        let cp = self.ensure_blurred_wallpaper(width, height)?;
        let mut img = image::open(cp).ok()?;
        if flip_y {
            img = img.flipv();
        }
        let raw = img.to_rgba8().into_raw();
        if self.gl_bytes_cache.len() > 4 {
            self.gl_bytes_cache.clear();
        }
        self.gl_bytes_cache.insert(key, raw.clone());
        Some(raw)
    }
}

fn fast_blur_rgb(src: &RgbImage, sigma: f32) -> RgbImage {
    // image::imageops::blur implements fast separable Gaussian blur natively
    image::imageops::blur(src, sigma)
}
