use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub fn parse_hex_rgb(value: &str) -> Option<(u8, u8, u8)> {
    let hex = value.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some((r, g, b))
}

pub fn hex_to_rgb_csv(value: &str) -> Option<String> {
    let (r, g, b) = parse_hex_rgb(value)?;
    Some(format!("{r},{g},{b}"))
}

/// Mix two `#rrggbb` colors identically to `omarchy-theme-color` / `omarchy-theme-set-templates`.
pub fn mix_hex(start: &str, end: &str, amount_spec: &str) -> Option<String> {
    let (sr, sg, sb) = parse_hex_rgb(start)?;
    let (er, eg, eb) = parse_hex_rgb(end)?;
    let trimmed = amount_spec.trim();
    let mut amount: f64 = if let Some(pct) = trimmed.strip_suffix('%') {
        pct.trim().parse::<f64>().ok()? / 100.0
    } else {
        let v = trimmed.parse::<f64>().ok()?;
        if v > 1.0 { v / 100.0 } else { v }
    };
    amount = amount.clamp(0.0, 1.0);
    let mix_c = |s: u8, e: u8| -> u8 {
        ((s as f64) * (1.0 - amount) + (e as f64) * amount + 0.5).floor().clamp(0.0, 255.0) as u8
    };
    Some(format!(
        "#{:02x}{:02x}{:02x}",
        mix_c(sr, er),
        mix_c(sg, eg),
        mix_c(sb, eb)
    ))
}

pub fn mix_hex_f64(start: &str, end: &str, amount: f64) -> String {
    let (sr, sg, sb) = parse_hex_rgb(start).unwrap_or((16, 19, 21));
    let (er, eg, eb) = parse_hex_rgb(end).unwrap_or((255, 255, 255));
    let a = amount.clamp(0.0, 1.0);
    let mix_c = |s: u8, e: u8| -> u8 {
        ((s as f64) * (1.0 - a) + (e as f64) * a).round().clamp(0.0, 255.0) as u8
    };
    format!("#{:02x}{:02x}{:02x}", mix_c(sr, er), mix_c(sg, eg), mix_c(sb, eb))
}

pub fn relative_luminance(hex: &str) -> f64 {
    let (r, g, b) = parse_hex_rgb(hex).unwrap_or((0, 0, 0));
    let chan = |c: u8| -> f64 {
        let v = (c as f64) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * chan(r) + 0.7152 * chan(g) + 0.0722 * chan(b)
}

pub fn wcag_contrast(a: &str, b: &str) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

pub fn readable_color(value: &str, background: &str, minimum: f64) -> String {
    if wcag_contrast(value, background) >= minimum {
        return value.to_string();
    }
    let target = if wcag_contrast("#ffffff", background) >= wcag_contrast("#000000", background) {
        "#ffffff"
    } else {
        "#000000"
    };
    for step in 1..=20 {
        let candidate = mix_hex_f64(value, target, (step as f64) / 20.0);
        if wcag_contrast(&candidate, background) >= minimum {
            return candidate;
        }
    }
    target.to_string()
}

pub fn rgb_to_hls(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let maxc = r.max(g).max(b);
    let minc = r.min(g).min(b);
    let l = (minc + maxc) / 2.0;
    if (maxc - minc).abs() < f64::EPSILON {
        return (0.0, l, 0.0);
    }
    let s = if l <= 0.5 {
        (maxc - minc) / (maxc + minc)
    } else {
        (maxc - minc) / (2.0 - maxc - minc)
    };
    let rc = (maxc - r) / (maxc - minc);
    let gc = (maxc - g) / (maxc - minc);
    let bc = (maxc - b) / (maxc - minc);
    let mut h = if (r - maxc).abs() < f64::EPSILON {
        bc - gc
    } else if (g - maxc).abs() < f64::EPSILON {
        2.0 + rc - bc
    } else {
        4.0 + gc - rc
    };
    h = (h / 6.0).rem_euclid(1.0);
    (h, l, s)
}

pub fn hls_to_rgb(h: f64, l: f64, s: f64) -> (f64, f64, f64) {
    if s.abs() < f64::EPSILON {
        return (l, l, l);
    }
    let m2 = if l <= 0.5 {
        l * (1.0 + s)
    } else {
        l + s - (l * s)
    };
    let m1 = 2.0 * l - m2;
    let v = |mut hue: f64| -> f64 {
        hue = hue.rem_euclid(1.0);
        if hue < 1.0 / 6.0 {
            m1 + (m2 - m1) * hue * 6.0
        } else if hue < 0.5 {
            m2
        } else if hue < 2.0 / 3.0 {
            m1 + (m2 - m1) * (2.0 / 3.0 - hue) * 6.0
        } else {
            m1
        }
    };
    (v(h + 1.0 / 3.0), v(h), v(h - 1.0 / 3.0))
}

fn valid_key(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn valid_value(s: &str) -> bool {
    s.bytes().all(|b| {
        b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'#' | b'(' | b')' | b',' | b'.' | b'_' | b'+' | b'/' | b'%' | b' ' | b'-'
            )
    })
}

/// Parse raw `colors.toml` matching `omarchy-theme-color --raw`.
pub fn parse_colors_raw(colors_file: &Path) -> Result<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    if !colors_file.is_file() {
        return Ok(map);
    }
    let text = fs::read_to_string(colors_file)
        .with_context(|| format!("read {}", colors_file.display()))?;
    for line in text.lines() {
        let Some((raw_k, raw_v)) = line.split_once('=') else {
            continue;
        };
        let key: String = raw_k
            .chars()
            .filter(|c| *c != '"' && *c != '\'' && *c != ' ')
            .collect();
        if key.is_empty() || key.starts_with('#') {
            continue;
        }
        let val = if let Some(idx) = raw_v.find(['"', '\'']) {
            let after = &raw_v[idx + 1..];
            if let Some(end) = after.find(['"', '\'']) {
                after[..end].to_string()
            } else {
                after.trim().to_string()
            }
        } else {
            raw_v.trim().to_string()
        };
        if !valid_key(&key) || !valid_value(&val) {
            continue;
        }
        map.insert(key, val);
    }
    Ok(map)
}

fn alias(map: &mut BTreeMap<String, String>, key: &str, fallback: &str) {
    let missing = map.get(key).is_none_or(|v| v.is_empty());
    if missing {
        if let Some(v) = map.get(fallback).cloned() {
            if !v.is_empty() {
                map.insert(key.to_string(), v);
            }
        }
    }
}

/// Full alias/fallback cascade matching `omarchy-theme-color --all`.
pub fn resolve_theme_colors(colors_file: &Path) -> Result<BTreeMap<String, String>> {
    let mut c = parse_colors_raw(colors_file)?;
    let legacy_palette_alias = [
        ("background", "bg"),
        ("dark_background", "dark_bg"),
        ("darker_background", "darker_bg"),
        ("lighter_background", "lighter_bg"),
        ("foreground", "fg"),
        ("dark_foreground", "dark_fg"),
        ("light_foreground", "light_fg"),
        ("bright_foreground", "bright_fg"),
    ];
    for (k, fb) in legacy_palette_alias {
        alias(&mut c, k, fb);
    }

    alias(&mut c, "background", "color0");
    alias(&mut c, "foreground", "color7");
    if let Some(v) = c.get("background").cloned() {
        if !v.is_empty() {
            c.insert("color0".into(), v);
        }
    }
    if let Some(v) = c.get("foreground").cloned() {
        if !v.is_empty() {
            c.insert("color7".into(), v);
        }
    }

    let legacy_alias = [
        ("red", "color1"),
        ("green", "color2"),
        ("yellow", "color3"),
        ("blue", "color4"),
        ("magenta", "color5"),
        ("cyan", "color6"),
        ("bright_red", "color9"),
        ("bright_green", "color10"),
        ("bright_yellow", "color11"),
        ("bright_blue", "color12"),
        ("bright_magenta", "color13"),
        ("bright_cyan", "color14"),
    ];
    for (k, fb) in legacy_alias {
        alias(&mut c, k, fb);
    }
    alias(&mut c, "magenta", "purple");
    alias(&mut c, "bright_magenta", "bright_purple");

    if c.get("light_foreground").is_none_or(|v| v.is_empty()) {
        let fb = c
            .get("color7")
            .or_else(|| c.get("foreground"))
            .cloned()
            .unwrap_or_default();
        if !fb.is_empty() {
            c.insert("light_foreground".into(), fb);
        }
    }
    if c.get("bright_foreground").is_none_or(|v| v.is_empty()) {
        let fb = c
            .get("color15")
            .or_else(|| c.get("foreground"))
            .cloned()
            .unwrap_or_default();
        if !fb.is_empty() {
            c.insert("bright_foreground".into(), fb);
        }
    }
    if let Some(bf) = c.get("bright_foreground").cloned() {
        c.insert("cursor".into(), bf);
    }
    if c.get("lighter_background").is_none_or(|v| v.is_empty()) {
        let fb = c
            .get("color0")
            .or_else(|| c.get("background"))
            .cloned()
            .unwrap_or_default();
        if !fb.is_empty() {
            c.insert("lighter_background".into(), fb);
        }
    }
    if c.get("dark_foreground").is_none_or(|v| v.is_empty()) {
        let fb = c
            .get("color8")
            .or_else(|| c.get("foreground"))
            .cloned()
            .unwrap_or_default();
        if !fb.is_empty() {
            c.insert("dark_foreground".into(), fb);
        }
    }
    if c.get("muted").is_none_or(|v| v.is_empty()) {
        let fb = c
            .get("color8")
            .or_else(|| c.get("dark_foreground"))
            .cloned()
            .unwrap_or_default();
        if !fb.is_empty() {
            c.insert("muted".into(), fb);
        }
    }
    if c.get("selection").is_none_or(|v| v.is_empty()) {
        let fb = c
            .get("selection_background")
            .or_else(|| c.get("color8"))
            .or_else(|| c.get("color0"))
            .or_else(|| c.get("background"))
            .cloned()
            .unwrap_or_default();
        if !fb.is_empty() {
            c.insert("selection".into(), fb);
        }
    }
    alias(&mut c, "selection_background", "selection");
    alias(&mut c, "selection_foreground", "bright_foreground");
    alias(&mut c, "orange", "yellow");
    if c.get("brown").is_none_or(|v| v.is_empty()) {
        if let Some(orange) = c.get("orange").and_then(|o| mix_hex(o, "#000000", "50%")) {
            c.insert("brown".into(), orange);
        }
    }
    if c.get("dark_background").is_none_or(|v| v.is_empty()) {
        if let Some(bg) = c.get("background").and_then(|v| mix_hex(v, "#000000", "25%")) {
            c.insert("dark_background".into(), bg);
        }
    }
    if c.get("darker_background").is_none_or(|v| v.is_empty()) {
        if let Some(bg) = c.get("background").and_then(|v| mix_hex(v, "#000000", "50%")) {
            c.insert("darker_background".into(), bg);
        }
    }
    for (bright, base) in [
        ("bright_red", "red"),
        ("bright_yellow", "yellow"),
        ("bright_green", "green"),
        ("bright_cyan", "cyan"),
        ("bright_blue", "blue"),
        ("bright_magenta", "magenta"),
    ] {
        if c.get(bright).is_none_or(|v| v.is_empty()) {
            if let Some(mixed) = c.get(base).and_then(|v| mix_hex(v, "#ffffff", "20%")) {
                c.insert(bright.into(), mixed);
            }
        }
    }
    alias(&mut c, "purple", "magenta");
    alias(&mut c, "bright_purple", "bright_magenta");

    let ansi_alias = [
        ("color0", "background"),
        ("color1", "red"),
        ("color2", "green"),
        ("color3", "yellow"),
        ("color4", "blue"),
        ("color5", "magenta"),
        ("color6", "cyan"),
        ("color7", "foreground"),
        ("color8", "muted"),
        ("color9", "bright_red"),
        ("color10", "bright_green"),
        ("color11", "bright_yellow"),
        ("color12", "bright_blue"),
        ("color13", "bright_magenta"),
        ("color14", "bright_cyan"),
        ("color15", "bright_foreground"),
    ];
    for (k, fb) in ansi_alias {
        alias(&mut c, k, fb);
    }

    for (canon, short) in legacy_palette_alias {
        if let Some(v) = c.get(canon).cloned() {
            if !v.is_empty() {
                c.insert(short.into(), v);
            }
        }
    }

    // Resolve theme mode
    alias(&mut c, "mode", "theme_type");
    if c.get("mode").is_none_or(|v| v.is_empty()) {
        let light_marker = colors_file
            .parent()
            .map(|p| p.join("light.mode").exists())
            .unwrap_or(false);
        let mode = if light_marker {
            "light"
        } else if let Some((r, g, b)) = c.get("background").and_then(|v| parse_hex_rgb(v)) {
            if (r as u16 + g as u16 + b as u16) > 382 {
                "light"
            } else {
                "dark"
            }
        } else {
            "dark"
        };
        c.insert("mode".into(), mode.into());
    }
    if let Some(m) = c.get("mode").cloned() {
        c.insert("theme_type".into(), m);
    }

    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mix_matches_awk() {
        assert_eq!(mix_hex("#1e1e2e", "#000000", "25%").unwrap(), "#171723");
        assert_eq!(mix_hex("#ff0000", "#ffffff", "20%").unwrap(), "#ff3333");
    }

    #[test]
    fn contrast_is_symmetric() {
        let c1 = wcag_contrast("#ffffff", "#101315");
        let c2 = wcag_contrast("#101315", "#ffffff");
        assert!((c1 - c2).abs() < 1e-9);
        assert!(c1 > 15.0);
    }
}
