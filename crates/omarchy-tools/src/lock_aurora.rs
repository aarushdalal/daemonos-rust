use cairo::{Context, Format, ImageSurface, LineCap, LinearGradient, RadialGradient};
use image::{ImageBuffer, ImageFormat, Rgb, RgbImage};
use rayon::prelude::*;
use std::collections::HashMap;
use std::f64::consts::PI;
use std::fs;
use std::path::Path;

fn hex_to_rgb(hex_str: &str) -> (f64, f64, f64) {
    let h = hex_str.trim().trim_start_matches('#');
    if h.len() < 6 {
        return (0.05, 0.02, 0.08);
    }
    let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(12) as f64 / 255.0;
    let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(5) as f64 / 255.0;
    let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(20) as f64 / 255.0;
    (r, g, b)
}

fn extract_toml_color(colors_path: &str, key: &str, default: &str) -> String {
    let Ok(raw) = fs::read_to_string(colors_path) else {
        return default.to_string();
    };
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(after) = trimmed.strip_prefix(key)
            && after.trim_start().starts_with('=')
            && let Some((_, rhs)) = trimmed.split_once('=')
        {
            let val = rhs.trim().trim_matches('"').trim_matches('\'');
            if val.starts_with('#') {
                return val.to_string();
            }
        }
    }
    default.to_string()
}

fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let (rf, gf, bf) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let mx = rf.max(gf).max(bf);
    let mn = rf.min(gf).min(bf);
    let df = mx - mn;
    let h = if (mx - mn).abs() < 1e-12 {
        0.0
    } else if (mx - rf).abs() < 1e-12 {
        (60.0 * ((gf - bf) / df) + 360.0) % 360.0
    } else if (mx - gf).abs() < 1e-12 {
        (60.0 * ((bf - rf) / df) + 120.0) % 360.0
    } else {
        (60.0 * ((rf - gf) / df) + 240.0) % 360.0
    };
    let s = if mx == 0.0 { 0.0 } else { df / mx };
    (h, s, mx)
}

fn extract_wallpaper_palette(bg_path: &str) -> Vec<(f64, f64, f64)> {
    if bg_path.is_empty() || !Path::new(bg_path).is_file() {
        return Vec::new();
    }
    let Ok(im) = image::open(bg_path) else {
        return Vec::new();
    };
    let small = image::imageops::resize(&im.to_rgb8(), 120, 120, image::imageops::FilterType::Triangle);
    let mut counts: HashMap<[u8; 3], u64> = HashMap::new();
    for p in small.pixels() {
        *counts.entry(p.0).or_insert(0) += 1;
    }

    let mut scored = Vec::new();
    for ([r, g, b], count) in counts {
        let (_h, s, v) = rgb_to_hsv(r, g, b);
        if v > 0.05 && v < 0.38 && s > 0.20 {
            let score = (count as f64) * s.powf(1.3) * (0.45 - v);
            scored.push((score, (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0)));
        }
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().take(4).map(|(_, col)| col).collect()
}

pub fn generate_fingerprint_icon(out_path: &Path, accent: (f64, f64, f64)) -> anyhow::Result<()> {
    let dim = 128i32;
    let mut surface = ImageSurface::create(Format::ARgb32, dim, dim)?;
    {
        let cr = Context::new(&surface)?;
        let cx = dim as f64 * 0.5;
        let cy = dim as f64 * 0.5;
        cr.set_source_rgba(accent.0, accent.1, accent.2, 0.95);
        cr.set_line_width(4.5);
        cr.set_line_cap(LineCap::Round);
        for r in [16.0, 26.0, 36.0, 46.0] {
            cr.new_sub_path();
            cr.arc(cx, cy + 4.0, r, 3.3, 6.1);
            cr.stroke()?;
        }
    }
    surface.flush();
    let stride = surface.stride() as usize;
    let data = surface.data()?;
    let mut rgba = image::RgbaImage::new(dim as u32, dim as u32);
    for y in 0..dim as usize {
        let row = &data[y * stride..(y + 1) * stride];
        for x in 0..dim as usize {
            let off = x * 4;
            let (b, g, r, a) = (row[off], row[off + 1], row[off + 2], row[off + 3]);
            let (ur, ug, ub) = if a > 0 {
                (
                    ((r as u16 * 255) / a as u16).min(255) as u8,
                    ((g as u16 * 255) / a as u16).min(255) as u8,
                    ((b as u16 * 255) / a as u16).min(255) as u8,
                )
            } else {
                (0, 0, 0)
            };
            rgba.put_pixel(x as u32, y as u32, image::Rgba([ur, ug, ub, a]));
        }
    }
    rgba.save_with_format(out_path, ImageFormat::Png)?;
    Ok(())
}

pub fn render_aurora_frame(
    idx: usize,
    num_frames: usize,
    width: i32,
    height: i32,
    bg_rgb: (f64, f64, f64),
    color_pool: &[(f64, f64, f64); 5],
) -> anyhow::Result<RgbImage> {
    let mut surface = ImageSurface::create(Format::ARgb32, width, height)?;
    {
        let cr = Context::new(&surface)?;
        let wf = width as f64;
        let hf = height as f64;

        let bg_grad = LinearGradient::new(0.0, 0.0, wf, hf);
        bg_grad.add_color_stop_rgb(0.0, bg_rgb.0 * 0.35, bg_rgb.1 * 0.35, bg_rgb.2 * 0.35);
        bg_grad.add_color_stop_rgb(1.0, bg_rgb.0 * 0.70, bg_rgb.1 * 0.70, bg_rgb.2 * 0.70);
        cr.set_source(&bg_grad)?;
        cr.paint()?;

        let t = (idx as f64 / num_frames as f64) * 2.0 * PI;
        let orbs = [
            (color_pool[0], 0.35, 0.40, 680.0, 0.24, 0.0),
            (color_pool[1], 0.68, 0.58, 720.0, 0.20, 1.5),
            (color_pool[2], 0.50, 0.28, 600.0, 0.22, 3.0),
            (color_pool[3], 0.28, 0.72, 560.0, 0.18, 4.5),
            (color_pool[4], 0.55, 0.65, 520.0, 0.16, 2.2),
        ];

        for (col, ox, oy, r_base, alpha, phase) in orbs {
            let cx = wf * (ox + 0.06 * (t + phase).sin());
            let cy = hf * (oy + 0.04 * (t + phase).cos());
            let rad = r_base + 45.0 * (t + phase * 1.4).sin();
            let grad = RadialGradient::new(cx, cy, 0.0, cx, cy, rad);
            grad.add_color_stop_rgba(0.0, col.0, col.1, col.2, alpha);
            grad.add_color_stop_rgba(0.35, col.0, col.1, col.2, alpha * 0.65);
            grad.add_color_stop_rgba(0.70, col.0, col.1, col.2, alpha * 0.25);
            grad.add_color_stop_rgba(1.0, 0.0, 0.0, 0.0, 0.0);
            cr.set_source(&grad)?;
            cr.paint()?;
        }

        let wave_layers = [
            (color_pool[0], 0.12, 0.45, 1.1, 0.0),
            (color_pool[1], 0.10, 0.60, 0.9, 2.0),
        ];
        for ((r, g, b), alpha, y_ratio, freq, phase) in wave_layers {
            let base_y = hf * y_ratio;
            let num_steps = 32usize;
            let step_w = wf / (num_steps - 1) as f64;
            let mut pts = Vec::with_capacity(num_steps);
            for i in 0..num_steps {
                let x = i as f64 * step_w;
                let norm_x = x / wf;
                let disp = (t + norm_x * freq * 3.0 + phase).sin() * (hf * 0.022)
                    + (t - norm_x * 2.0).cos() * (hf * 0.012);
                pts.push((x, base_y + disp));
            }
            cr.new_path();
            cr.move_to(0.0, hf);
            cr.line_to(pts[0].0, pts[0].1);
            for i in 0..pts.len() - 1 {
                let (p0, p1) = (pts[i], pts[i + 1]);
                cr.curve_to(p0.0, p0.1, (p0.0 + p1.0) * 0.5, (p0.1 + p1.1) * 0.5, p1.0, p1.1);
            }
            cr.line_to(wf, hf);
            cr.close_path();

            let w_grad = LinearGradient::new(0.0, base_y - hf * 0.18, 0.0, base_y + hf * 0.28);
            w_grad.add_color_stop_rgba(0.0, r, g, b, 0.0);
            w_grad.add_color_stop_rgba(0.4, r, g, b, alpha);
            w_grad.add_color_stop_rgba(0.7, r, g, b, alpha * 0.5);
            w_grad.add_color_stop_rgba(1.0, 0.0, 0.0, 0.0, 0.0);
            cr.set_source(&w_grad)?;
            cr.fill()?;
        }
    }

    surface.flush();
    let stride = surface.stride() as usize;
    let data = surface.data()?;
    let mut rgb = ImageBuffer::<Rgb<u8>, Vec<u8>>::new(width as u32, height as u32);
    for y in 0..height as usize {
        let row = &data[y * stride..(y + 1) * stride];
        for x in 0..width as usize {
            let off = x * 4;
            rgb.put_pixel(x as u32, y as u32, Rgb([row[off + 2], row[off + 1], row[off]]));
        }
    }
    Ok(image::imageops::blur(&rgb, 14.0))
}

pub fn run(args: &[String]) -> i32 {
    let mut wallpaper = String::new();
    let mut colors_file = String::new();
    let mut out_dir = String::new();
    let mut cache_dir = String::new();
    let mut frames: usize = 24;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--wallpaper" if i + 1 < args.len() => {
                wallpaper = args[i + 1].clone();
                i += 2;
            }
            "--colors-file" if i + 1 < args.len() => {
                colors_file = args[i + 1].clone();
                i += 2;
            }
            "--out-dir" if i + 1 < args.len() => {
                out_dir = args[i + 1].clone();
                i += 2;
            }
            "--cache-dir" if i + 1 < args.len() => {
                cache_dir = args[i + 1].clone();
                i += 2;
            }
            "--frames" if i + 1 < args.len() => {
                frames = args[i + 1].parse().unwrap_or(24);
                i += 2;
            }
            "-h" | "--help" => {
                println!(
                    "Usage: omarchy-lock-gen-aurora --out-dir DIR --cache-dir DIR [--wallpaper PATH] [--colors-file PATH] [--frames 24]"
                );
                return 0;
            }
            _ => i += 1,
        }
    }

    if out_dir.is_empty() || cache_dir.is_empty() {
        eprintln!("--out-dir and --cache-dir are required");
        return 2;
    }
    let _ = fs::create_dir_all(&out_dir);
    let _ = fs::create_dir_all(&cache_dir);

    let bg_hex = extract_toml_color(&colors_file, "background", "#050209");
    let accent_hex = extract_toml_color(&colors_file, "accent", "#c026d3");
    let sec_hex = extract_toml_color(&colors_file, "cyan", "#dbc5ff");

    let bg_rgb = hex_to_rgb(&bg_hex);
    let accent_rgb = hex_to_rgb(&accent_hex);
    let sec_rgb = hex_to_rgb(&sec_hex);

    let accent_dark = (accent_rgb.0 * 0.40, accent_rgb.1 * 0.40, accent_rgb.2 * 0.40);
    let sec_dark = (sec_rgb.0 * 0.35, sec_rgb.1 * 0.35, sec_rgb.2 * 0.35);

    let fp_path = Path::new(&cache_dir).join("fingerprint.png");
    let _ = generate_fingerprint_icon(&fp_path, accent_rgb);

    let wp_colors = extract_wallpaper_palette(&wallpaper);
    let mut pool_vec = vec![accent_dark, sec_dark];
    pool_vec.extend(wp_colors);
    while pool_vec.len() < 5 {
        pool_vec.push(accent_dark);
    }
    let pool = [pool_vec[0], pool_vec[1], pool_vec[2], pool_vec[3], pool_vec[4]];

    let num_frames = frames.max(12);
    let out_root = Path::new(&out_dir);
    let ok = (0..num_frames)
        .into_par_iter()
        .all(|idx| {
            let Ok(blurred) = render_aurora_frame(idx, num_frames, 1920, 1080, bg_rgb, &pool) else {
                return false;
            };
            let dest = out_root.join(format!("frame_{idx}.png"));
            blurred.save_with_format(&dest, ImageFormat::Png).is_ok()
        });
    if !ok {
        eprintln!("Failed to generate aurora frames");
        return 1;
    }

    let frame_0 = out_root.join("frame_0.png");
    let baseline = Path::new(&cache_dir).join("lock-wallpaper.png");
    if frame_0.is_file() {
        let _ = fs::copy(frame_0, baseline);
    }

    println!("Synthesized {num_frames} looping darker aurora frames successfully.");
    0
}
