use anyhow::Result;
use omarchy_core::theme::{hls_to_rgb, parse_hex_rgb, resolve_theme_colors, rgb_to_hls};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

fn tone(value: &str, lightness: f64) -> Result<String> {
    let (r, g, b) = parse_hex_rgb(value)
        .ok_or_else(|| anyhow::anyhow!("Expected a six-digit colour, got {value}"))?;
    let (hue, _, sat) = rgb_to_hls(r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let (nr, ng, nb) = hls_to_rgb(hue, lightness, sat.min(0.65));
    Ok(format!(
        "#{:02x}{:02x}{:02x}",
        (nr * 255.0).round().clamp(0.0, 255.0) as u8,
        (ng * 255.0).round().clamp(0.0, 255.0) as u8,
        (nb * 255.0).round().clamp(0.0, 255.0) as u8,
    ))
}

fn lightness(value: &str) -> f64 {
    let Some((r, g, b)) = parse_hex_rgb(value) else {
        return 0.0;
    };
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    (rf.min(gf).min(bf) + rf.max(gf).max(bf)) / 2.0
}

fn is_light(mode: &str, background: &str) -> bool {
    mode.eq_ignore_ascii_case("light") || lightness(background) > 0.44
}

pub fn project_dark_palette_if_light(next_theme_dir: &Path) -> Result<()> {
    let colors_file = next_theme_dir.join("colors.toml");
    if !colors_file.is_file() {
        anyhow::bail!("Missing theme palette: {}", colors_file.display());
    }

    let mut palette = resolve_theme_colors(&colors_file)?;
    let background = palette
        .get("background")
        .cloned()
        .unwrap_or_else(|| "#141414".to_string());
    let mode = palette
        .get("mode")
        .cloned()
        .unwrap_or_else(|| "dark".to_string());
    if !is_light(&mode, &background) {
        return Ok(());
    }

    let foreground = palette
        .get("foreground")
        .cloned()
        .unwrap_or_else(|| "#dedee5".to_string());
    let surface = tone(&background, 0.095)?;
    let accent = palette
        .get("accent")
        .or_else(|| palette.get("blue"))
        .cloned()
        .unwrap_or_else(|| foreground.clone());

    let mut colours: BTreeMap<String, String> = BTreeMap::new();
    colours.insert("background".into(), surface);
    colours.insert("dark_background".into(), tone(&background, 0.07)?);
    colours.insert("darker_background".into(), tone(&background, 0.055)?);
    colours.insert("lighter_background".into(), tone(&background, 0.15)?);
    colours.insert("foreground".into(), tone(&foreground, 0.86)?);
    colours.insert("dark_foreground".into(), tone(&foreground, 0.68)?);
    colours.insert("light_foreground".into(), tone(&foreground, 0.90)?);
    colours.insert("bright_foreground".into(), tone(&foreground, 0.94)?);
    colours.insert("accent".into(), tone(&accent, 0.67)?);
    colours.insert("muted".into(), tone(&foreground, 0.55)?);
    colours.insert("border".into(), tone(&accent, 0.38)?);
    let sel = tone(&accent, 0.27)?;
    colours.insert("selection".into(), sel.clone());
    colours.insert("selection_background".into(), sel);
    colours.insert("selection_foreground".into(), tone(&foreground, 0.94)?);
    colours.insert("dark_accent".into(), tone(&accent, 0.25)?);
    colours.insert("active_border_color".into(), tone(&accent, 0.62)?);

    for name in [
        "red",
        "green",
        "yellow",
        "blue",
        "magenta",
        "cyan",
        "orange",
        "brown",
        "primary",
        "secondary",
        "tertiary",
    ] {
        let base = palette.get(name).unwrap_or(&accent);
        if let Ok(t) = tone(base, 0.66) {
            colours.insert(name.into(), t);
        }
        let bright_key = format!("bright_{name}");
        if let Some(bv) = palette.get(&bright_key) {
            if let Ok(t) = tone(bv, 0.76) {
                colours.insert(bright_key, t);
            }
        }
    }

    for (short, key) in [
        ("bg", "background"),
        ("dark_bg", "dark_background"),
        ("darker_bg", "darker_background"),
        ("lighter_bg", "lighter_background"),
        ("fg", "foreground"),
        ("dark_fg", "dark_foreground"),
        ("light_fg", "light_foreground"),
        ("bright_fg", "bright_foreground"),
        ("cursor", "bright_foreground"),
        ("purple", "magenta"),
        ("bright_purple", "bright_magenta"),
    ] {
        if let Some(v) = colours.get(key).cloned() {
            colours.insert(short.into(), v);
        }
    }

    let ansi = [
        "background",
        "red",
        "green",
        "yellow",
        "blue",
        "magenta",
        "cyan",
        "foreground",
        "muted",
        "bright_red",
        "bright_green",
        "bright_yellow",
        "bright_blue",
        "bright_magenta",
        "bright_cyan",
        "bright_foreground",
    ];
    for (idx, key) in ansi.iter().enumerate() {
        let val = colours.get(*key).cloned().or_else(|| {
            let base = key.strip_prefix("bright_")?;
            colours.get(base).and_then(|v| tone(v, 0.76).ok())
        });
        if let Some(v) = val {
            colours.insert(format!("color{idx}"), v);
        }
    }

    for (k, v) in colours {
        palette.insert(k, v);
    }
    palette.insert("mode".into(), "dark".into());
    palette.insert("theme_type".into(), "dark".into());
    palette.remove("hyprland_active_border");
    palette.remove("hyprland_inactive_border");

    let mut out = String::from("# Dark desktop projection of the selected palette.\n");
    for (k, v) in &palette {
        if !v.is_empty() {
            out.push_str(&format!("{k} = {}\n", serde_json::to_string(v)?));
        }
    }

    let _ = fs::remove_file(&colors_file);
    fs::write(&colors_file, out)?;

    let replacements = [
        "alacritty.toml",
        "foot.ini",
        "ghostty.conf",
        "kitty.conf",
        "btop.theme",
        "chromium.theme",
        "helix.toml",
        "hyprland.lua",
        "hyprlock.conf",
        "mako.ini",
        "neovim.lua",
        "shell.toml",
        "swayosd.css",
        "vscode.json",
        "vscode-theme.json",
        "zed.json",
        "wofi.css",
        "waybar.css",
        "light.mode",
    ];
    for name in replacements {
        let _ = fs::remove_file(next_theme_dir.join(name));
    }
    if let Ok(entries) = fs::read_dir(next_theme_dir) {
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("shell.") && name.ends_with(".toml") {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    Ok(())
}
