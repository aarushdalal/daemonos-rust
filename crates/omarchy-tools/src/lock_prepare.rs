use chrono::Utc;
use image::{imageops::FilterType, ImageBuffer, ImageFormat, RgbImage};
use omarchy_core::io::{atomic_write_bytes, atomic_write_str, FileLock};
use omarchy_core::paths;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const REVISION: u32 = 5;

fn normalize_hex(value: &str, default: &str) -> String {
    let clean = value.trim().strip_prefix('#').unwrap_or(value.trim());
    if clean.len() == 6 && clean.chars().all(|c| c.is_ascii_hexdigit()) {
        format!("#{}", clean.to_ascii_lowercase())
    } else {
        default.to_string()
    }
}

fn parse_rgb_u8(hex: &str) -> [u8; 3] {
    let h = hex.strip_prefix('#').unwrap_or(hex);
    let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(16);
    let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(19);
    let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(21);
    [r, g, b]
}

fn parse_rgb_f64(hex: &str) -> [f64; 3] {
    let [r, g, b] = parse_rgb_u8(hex);
    [r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0]
}

fn rel_luminance(hex: &str) -> f64 {
    let [r, g, b] = parse_rgb_f64(hex);
    let conv = |c: f64| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * conv(r) + 0.7152 * conv(g) + 0.0722 * conv(b)
}

pub fn contrast_ratio(a: &str, b: &str) -> f64 {
    let la = rel_luminance(a);
    let lb = rel_luminance(b);
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

pub fn mix_hex(a: &str, b: &str, amount: f64) -> String {
    let ca = parse_rgb_u8(a);
    let cb = parse_rgb_u8(b);
    let ch = |x: u8, y: u8| -> u8 {
        ((x as f64) * (1.0 - amount) + (y as f64) * amount)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    format!(
        "#{:02x}{:02x}{:02x}",
        ch(ca[0], cb[0]),
        ch(ca[1], cb[1]),
        ch(ca[2], cb[2])
    )
}

pub fn readable(value: &str, background: &str, minimum: f64) -> String {
    if contrast_ratio(value, background) >= minimum {
        return value.to_string();
    }
    let target = if contrast_ratio("#ffffff", background) >= contrast_ratio("#000000", background) {
        "#ffffff"
    } else {
        "#000000"
    };
    for step in 1..=20 {
        let candidate = mix_hex(value, target, step as f64 / 20.0);
        if contrast_ratio(&candidate, background) >= minimum {
            return candidate;
        }
    }
    target.to_string()
}

pub fn compute_lock_palette(data: &toml::map::Map<String, toml::Value>) -> BTreeMap<&'static str, String> {
    let get_s = |k: &str| {
        data.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    let bg = normalize_hex(&get_s("background"), "#101315");
    let fg = normalize_hex(&get_s("foreground"), "#eeeeee");
    let surface = mix_hex(&bg, &fg, 0.065);
    let text = readable(&fg, &surface, 7.0);
    let raw_accent = normalize_hex(&get_s("accent"), &fg);
    let accent = readable(&raw_accent, &surface, 4.5);
    let field = mix_hex(&bg, &surface, 0.2);
    let muted = readable(&mix_hex(&text, &surface, 0.35), &surface, 4.5);
    let secondary = readable(&mix_hex(&accent, &text, 0.45), &surface, 4.5);
    let error = if contrast_ratio("#ef738a", &surface) >= 4.5 {
        "#ef738a"
    } else {
        "#a32242"
    }
    .to_string();
    let warm = if contrast_ratio("#e6d1a4", &surface) >= 4.5 {
        "#e6d1a4"
    } else {
        "#86620e"
    }
    .to_string();

    let mut map = BTreeMap::new();
    map.insert("accent", accent.clone());
    map.insert("bg", bg);
    map.insert("error", error);
    map.insert("field", field);
    map.insert("muted", muted);
    map.insert("secondary", secondary);
    map.insert("surface", surface);
    map.insert("surface_border", accent);
    map.insert("text", text);
    map.insert("warm", warm);
    map
}

fn rgba_str(hex: &str, alpha: &str) -> String {
    let [r, g, b] = parse_rgb_u8(hex);
    format!("rgba({r}, {g}, {b}, {alpha})")
}

fn resize_cover_1080p(path: &Path) -> Option<RgbImage> {
    let img = image::open(path).ok()?.to_rgb8();
    let (sw, sh) = img.dimensions();
    if sw == 0 || sh == 0 {
        return None;
    }
    let (tw, th) = (1920u32, 1080u32);
    let scale = (tw as f64 / sw as f64).max(th as f64 / sh as f64);
    let rw = ((sw as f64) * scale).round().max(tw as f64) as u32;
    let rh = ((sh as f64) * scale).round().max(th as f64) as u32;
    let resized = image::imageops::resize(&img, rw, rh, FilterType::Triangle);
    let ox = (rw - tw) / 2;
    let oy = (rh - th) / 2;
    Some(image::imageops::crop_imm(&resized, ox, oy, tw, th).to_image())
}

pub fn run(_args: &[String]) -> i32 {
    let home = paths::home_dir();
    let cache = paths::xdg_cache_home().join("omarchy/lockscreen");
    let _ = fs::create_dir_all(&cache);
    let Ok(Some(_lock)) = FileLock::try_acquire(&cache.join(".prepare.lock")) else {
        return 0;
    };

    let state = paths::xdg_state_home().join("omarchy");
    let theme_file = state.join("current/theme/colors.toml");
    let data: toml::map::Map<String, toml::Value> = fs::read_to_string(&theme_file)
        .ok()
        .and_then(|s| toml::from_str::<toml::Value>(&s).ok())
        .and_then(|v| v.as_table().cloned())
        .unwrap_or_default();

    let colors = compute_lock_palette(&data);
    let link = state.join("current/background");
    let source = if link.exists() {
        fs::canonicalize(&link).ok()
    } else {
        None
    };

    let stamp = match source.as_ref().filter(|p| p.is_file()) {
        Some(p) => match fs::metadata(p) {
            Ok(md) => json!([p.to_string_lossy(), md.len(), md.mtime_nsec()]),
            Err(_) => serde_json::Value::Null,
        },
        None => serde_json::Value::Null,
    };

    let sig_payload = json!([REVISION, stamp, colors]).to_string();
    let mut hasher = Sha256::new();
    hasher.update(sig_payload.as_bytes());
    let key: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();

    let prev_sig = fs::read_to_string(cache.join("metadata.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("signature").and_then(|x| x.as_str()).map(ToString::to_string));

    let wallpaper = cache.join("background-blur.png");
    if prev_sig.as_deref() != Some(key.as_str()) || !wallpaper.is_file() {
        let base_img = source
            .as_deref()
            .filter(|p| p.is_file())
            .and_then(resize_cover_1080p)
            .unwrap_or_else(|| {
                let bg_rgb = parse_rgb_u8(colors.get("bg").map(String::as_str).unwrap_or("#101315"));
                ImageBuffer::from_pixel(1920, 1080, image::Rgb(bg_rgb))
            });
        let blurred = image::imageops::blur(&base_img, 3.5);
        let mut png_bytes = std::io::Cursor::new(Vec::new());
        if blurred.write_to(&mut png_bytes, ImageFormat::Png).is_ok() {
            let _ = atomic_write_bytes(&wallpaper, png_bytes.get_ref(), Some(0o644));
        }
    }

    let conf = home.join(".config/hypr");
    let mut values = String::from(
        "# Generated by omarchy-lock-prepare. Layout: ~/.config/omarchy/lock/hyprlock.conf.tpl\n",
    );
    for (name, value) in &colors {
        let alpha = match *name {
            "bg" => "0",
            "surface" => "0.94",
            "surface_border" => "0.3",
            _ => "1",
        };
        values.push_str(&format!("${name} = {}\n", rgba_str(value, alpha)));
    }
    values.push_str(&format!("$wallpaper = {}\n", wallpaper.display()));
    let _ = atomic_write_str(&conf.join("hyprlock-colors.conf"), &values);

    let tpl_path = home.join(".config/omarchy/lock/hyprlock.conf.tpl");
    if let Ok(layout) = fs::read_to_string(&tpl_path) {
        let reduced = fs::read_to_string(state.join("reduced-motion"))
            .ok()
            .is_some_and(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"));
        let rendered = layout
            .replace("@HOME@", &home.to_string_lossy())
            .replace("@ANIMATIONS@", if reduced { "false" } else { "true" });
        let _ = atomic_write_str(&conf.join("hyprlock.conf"), &rendered);
    }

    let mut meta = serde_json::Map::new();
    meta.insert("revision".into(), json!(REVISION));
    meta.insert("signature".into(), json!(key));
    meta.insert(
        "wallpaper_source".into(),
        json!(source.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()),
    );
    meta.insert("wallpaper_cached".into(), json!(wallpaper.to_string_lossy()));
    meta.insert("cached_at".into(), json!(Utc::now().to_rfc3339()));
    for (k, v) in colors {
        meta.insert(k.to_string(), json!(v));
    }
    if let Ok(pretty) = serde_json::to_string_pretty(&serde_json::Value::Object(meta)) {
        let _ = atomic_write_str(&cache.join("metadata.json"), &(pretty + "\n"));
    }

    println!("Modern native lock prepared. No theme or session changes applied.");
    0
}
