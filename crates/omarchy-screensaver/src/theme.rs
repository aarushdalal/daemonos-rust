use crate::config::load_toml_string_map;
use omarchy_core::io::stat_sig;
use omarchy_core::paths;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

pub type Rgba = [f64; 4];

pub fn hex_to_rgba(hex_str: &str, alpha: f64) -> Rgba {
    let s = hex_str.trim().trim_start_matches('#');
    if s.len() == 3 {
        let b = s.as_bytes();
        let hex = |c: u8| -> Option<f64> {
            let v = (c as char).to_digit(16)?;
            Some(((v * 17) as f64) / 255.0)
        };
        if let (Some(r), Some(g), Some(bl)) = (hex(b[0]), hex(b[1]), hex(b[2])) {
            return [r, g, bl, alpha];
        }
    } else if s.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        ) {
            return [r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0, alpha];
        }
    } else if s.len() == 8 {
        if let (Ok(r), Ok(g), Ok(b), Ok(a)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
            u8::from_str_radix(&s[6..8], 16),
        ) {
            return [
                r as f64 / 255.0,
                g as f64 / 255.0,
                b as f64 / 255.0,
                (a as f64 / 255.0) * alpha,
            ];
        }
    }
    [1.0, 1.0, 1.0, alpha]
}

pub fn with_alpha(rgba: Rgba, alpha: f64) -> Rgba {
    [rgba[0], rgba[1], rgba[2], alpha]
}

pub fn color_luminance(hex_str: &str) -> f64 {
    let [r, g, b, _] = hex_to_rgba(hex_str, 1.0);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn srgb_channel_to_linear(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.03928 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub fn relative_luminance(rgba: Rgba) -> f64 {
    0.2126 * srgb_channel_to_linear(rgba[0])
        + 0.7152 * srgb_channel_to_linear(rgba[1])
        + 0.0722 * srgb_channel_to_linear(rgba[2])
}

pub fn contrast_ratio(c1: Rgba, c2: Rgba) -> f64 {
    let l1 = relative_luminance(c1);
    let l2 = relative_luminance(c2);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

pub fn mix_rgba(a: Rgba, b: Rgba, t: f64) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ]
}

#[derive(Clone, Debug)]
pub struct ThemePalette {
    pub name: String,
    pub mode: String,
    pub is_dark: bool,
    pub hex_background: String,
    pub hex_surface: String,
    pub hex_foreground: String,
    pub hex_bright_foreground: String,
    pub hex_light_foreground: String,
    pub hex_dark_foreground: String,
    pub hex_muted: String,
    pub hex_selection: String,
    pub hex_accent: String,
    pub hex_primary: String,
    pub hex_secondary: String,
    pub hex_dark_accent: String,
    pub hex_red: String,
    pub hex_green: String,
    pub hex_yellow: String,
    pub hex_blue: String,
    pub hex_magenta: String,
    pub hex_cyan: String,
    pub hex_orange: String,

    pub background: Rgba,
    pub surface: Rgba,
    pub foreground: Rgba,
    pub bright_foreground: Rgba,
    pub light_foreground: Rgba,
    pub dark_foreground: Rgba,
    pub muted: Rgba,
    pub selection: Rgba,
    pub accent: Rgba,
    pub primary: Rgba,
    pub secondary: Rgba,
    pub dark_accent: Rgba,
    pub danger: Rgba,
    pub warning: Rgba,
    pub success: Rgba,
    pub info: Rgba,
    pub cyan: Rgba,
    pub magenta: Rgba,
    pub blue: Rgba,
    pub green: Rgba,
    pub yellow: Rgba,
    pub red: Rgba,

    pub bg_glow: Rgba,
    pub card_bg: Rgba,
    pub card_border: Rgba,
    pub accent_glow: Rgba,
    pub particle_color: Rgba,
}

impl ThemePalette {
    pub fn from_map(name: impl Into<String>, data: &HashMap<String, String>) -> Self {
        let name = name.into();
        let get_first = |keys: &[&str], default: &str| -> String {
            for k in keys {
                if let Some(v) = data.get(*k)
                    && !v.is_empty()
                {
                    return v.clone();
                }
            }
            default.to_string()
        };

        let raw_mode = data
            .get("mode")
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_default();
        let is_dark = match raw_mode.as_str() {
            "light" => false,
            "dark" => true,
            _ => {
                let bg_cand = get_first(
                    &["background", "bg", "dark_background", "dark_bg"],
                    "#0a080c",
                );
                color_luminance(&bg_cand) < 0.5
            }
        };
        let mode = if is_dark { "dark" } else { "light" }.to_string();

        let (
            hex_background,
            hex_surface,
            hex_foreground,
            hex_bright_foreground,
            hex_light_foreground,
            hex_dark_foreground,
            hex_muted,
        ) = if is_dark {
            let fg = get_first(&["foreground", "fg"], "#e7e1e4");
            let dfg = get_first(&["dark_foreground", "dark_fg", "muted"], "#81b8a8");
            (
                get_first(
                    &[
                        "darker_background",
                        "darker_bg",
                        "dark_background",
                        "dark_bg",
                        "background",
                        "bg",
                    ],
                    "#0a080c",
                ),
                get_first(
                    &[
                        "dark_background",
                        "dark_bg",
                        "lighter_background",
                        "lighter_bg",
                        "surface",
                        "background",
                        "bg",
                    ],
                    "#110e14",
                ),
                fg.clone(),
                get_first(&["bright_foreground", "bright_fg"], &fg),
                get_first(&["light_foreground", "light_fg"], &fg),
                dfg.clone(),
                get_first(&["muted"], &dfg),
            )
        } else {
            let fg = get_first(&["foreground", "fg"], "#4c4f69");
            (
                get_first(
                    &[
                        "background",
                        "bg",
                        "lighter_background",
                        "lighter_bg",
                    ],
                    "#eff1f5",
                ),
                get_first(
                    &[
                        "lighter_background",
                        "lighter_bg",
                        "dark_background",
                        "dark_bg",
                        "surface",
                    ],
                    "#e3e4e8",
                ),
                fg.clone(),
                get_first(&["bright_foreground", "bright_fg"], &fg),
                get_first(&["light_foreground", "light_fg"], &fg),
                get_first(&["dark_foreground", "dark_fg"], "#878580"),
                get_first(&["muted"], "#acb0be"),
            )
        };

        let hex_selection = data
            .get("selection")
            .cloned()
            .unwrap_or_else(|| hex_surface.clone());
        let hex_accent = get_first(&["accent", "primary"], "#9434b5");
        let hex_primary = hex_accent.clone();
        let hex_secondary = if let Some(s) = data.get("secondary") {
            s.clone()
        } else if is_dark {
            get_first(
                &["magenta", "red", "dark_foreground", "light_foreground"],
                &hex_accent,
            )
        } else {
            get_first(
                &["magenta", "red", "light_foreground", "dark_foreground"],
                &hex_accent,
            )
        };
        let hex_dark_accent = if let Some(da) = data.get("dark_accent").or_else(|| data.get("on_primary")) {
            da.clone()
        } else {
            let acc = hex_to_rgba(&hex_accent, 1.0);
            format!(
                "#{:02x}{:02x}{:02x}",
                (acc[0] * 0.40 * 255.0) as u8,
                (acc[1] * 0.40 * 255.0) as u8,
                (acc[2] * 0.40 * 255.0) as u8
            )
        };

        let hex_red = get_first(&["red"], "#ff554a");
        let hex_green = get_first(&["green"], "#549e6a");
        let hex_yellow = get_first(&["yellow"], "#e0adfb");
        let hex_blue = get_first(&["blue"], "#9778ca");
        let hex_magenta = get_first(&["magenta"], "#a866c5");
        let hex_cyan = get_first(&["cyan"], "#9778ca");
        let hex_orange = get_first(&["orange"], "#f6bce7");

        let background = hex_to_rgba(&hex_background, 1.0);
        let surface = hex_to_rgba(&hex_surface, 1.0);
        let foreground = hex_to_rgba(&hex_foreground, 1.0);
        let bright_foreground = hex_to_rgba(&hex_bright_foreground, 1.0);
        let light_foreground = hex_to_rgba(&hex_light_foreground, 1.0);
        let dark_foreground = hex_to_rgba(&hex_dark_foreground, 1.0);
        let muted = hex_to_rgba(&hex_muted, 1.0);
        let selection = hex_to_rgba(&hex_selection, 1.0);
        let accent = hex_to_rgba(&hex_accent, 1.0);
        let primary = hex_to_rgba(&hex_primary, 1.0);
        let secondary = hex_to_rgba(&hex_secondary, 1.0);
        let dark_accent = hex_to_rgba(&hex_dark_accent, 1.0);
        let danger = hex_to_rgba(&hex_red, 1.0);
        let warning = hex_to_rgba(&hex_yellow, 1.0);
        let success = hex_to_rgba(&hex_green, 1.0);
        let info = hex_to_rgba(&hex_cyan, 1.0);

        Self {
            name,
            mode,
            is_dark,
            hex_background,
            hex_surface,
            hex_foreground,
            hex_bright_foreground,
            hex_light_foreground,
            hex_dark_foreground,
            hex_muted,
            hex_selection,
            hex_accent,
            hex_primary,
            hex_secondary,
            hex_dark_accent,
            hex_red,
            hex_green,
            hex_yellow,
            hex_blue: hex_blue.clone(),
            hex_magenta: hex_magenta.clone(),
            hex_cyan,
            hex_orange,
            background,
            surface,
            foreground,
            bright_foreground,
            light_foreground,
            dark_foreground,
            muted,
            selection,
            accent,
            primary,
            secondary,
            dark_accent,
            danger,
            warning,
            success,
            info,
            cyan: info,
            magenta: hex_to_rgba(&hex_magenta, 1.0),
            blue: hex_to_rgba(&hex_blue, 1.0),
            green: success,
            yellow: warning,
            red: danger,
            bg_glow: with_alpha(accent, 0.08),
            card_bg: with_alpha(surface, 0.76),
            card_border: with_alpha(accent, 0.28),
            accent_glow: with_alpha(accent, 0.35),
            particle_color: with_alpha(accent, 0.85),
        }
    }

    pub fn ensure_contrast(
        &self,
        color: Rgba,
        against: Option<Rgba>,
        min_ratio: f64,
        target: Option<Rgba>,
    ) -> Rgba {
        let bg = against.unwrap_or(self.surface);
        if contrast_ratio(color, bg) >= min_ratio {
            return color;
        }
        let mut fallback = target.unwrap_or(if self.is_dark {
            self.bright_foreground
        } else {
            self.foreground
        });
        if contrast_ratio(fallback, bg) < min_ratio {
            fallback = if self.is_dark {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                [0.05, 0.05, 0.07, 1.0]
            };
        }
        let mut lo = 0.0;
        let mut hi = 1.0;
        let mut best = fallback;
        for _ in 0..10 {
            let mid = (lo + hi) * 0.5;
            let cand = mix_rgba(color, fallback, mid);
            if contrast_ratio(cand, bg) >= min_ratio {
                best = cand;
                hi = mid;
            } else {
                lo = mid;
            }
        }
        [best[0], best[1], best[2], color[3]]
    }

    pub fn backdrop_color(&self, alpha: f64) -> Rgba {
        with_alpha(self.surface, alpha)
    }

    pub fn text_primary_color(&self, fade: f64) -> Rgba {
        let c = self.ensure_contrast(self.bright_foreground, Some(self.surface), 7.0, None);
        with_alpha(c, fade)
    }

    pub fn text_secondary_color(&self, fade: f64) -> Rgba {
        let base = if self.is_dark {
            self.foreground
        } else {
            self.light_foreground
        };
        let c = self.ensure_contrast(base, Some(self.surface), 5.2, None);
        with_alpha(c, fade * 0.96)
    }

    pub fn text_muted_color(&self, fade: f64) -> Rgba {
        let c = self.ensure_contrast(
            self.dark_foreground,
            Some(self.surface),
            4.6,
            Some(self.foreground),
        );
        let mult = if self.is_dark { 0.88 } else { 0.90 };
        with_alpha(c, fade * mult)
    }

    pub fn text_accent_color(&self, fade: f64) -> Rgba {
        let c = self.ensure_contrast(
            self.accent,
            Some(self.surface),
            4.5,
            Some(self.bright_foreground),
        );
        with_alpha(c, fade)
    }

    pub fn text_secondary_accent_color(&self, fade: f64) -> Rgba {
        let c = self.ensure_contrast(
            self.secondary,
            Some(self.surface),
            4.5,
            Some(self.foreground),
        );
        with_alpha(c, fade)
    }

    pub fn graphic_color(&self, color: Rgba, fade: f64, min_ratio: f64) -> Rgba {
        let adapted = self.ensure_contrast(color, Some(self.surface), min_ratio, Some(self.foreground));
        with_alpha(adapted, fade * color[3])
    }

    pub fn graphic_accent_color(&self, fade: f64) -> Rgba {
        self.graphic_color(self.accent, fade, 3.0)
    }

    pub fn graphic_secondary_color(&self, fade: f64) -> Rgba {
        self.graphic_color(self.secondary, fade, 3.0)
    }

    pub fn card_border_color(&self, fade: f64) -> Rgba {
        let adapted =
            self.ensure_contrast(self.accent, Some(self.surface), 2.2, Some(self.foreground));
        with_alpha(adapted, fade)
    }

    pub fn track_arc_color(&self, fade: f64) -> Rgba {
        if self.is_dark {
            with_alpha(self.bright_foreground, 0.12 * fade)
        } else {
            with_alpha(self.foreground, 0.14 * fade)
        }
    }

    pub fn track_tick_inactive_color(&self, fade: f64) -> Rgba {
        if self.is_dark {
            with_alpha(self.bright_foreground, 0.16 * fade)
        } else {
            with_alpha(self.foreground, 0.20 * fade)
        }
    }
}

pub fn caelestia_running() -> bool {
    let Ok(entries) = fs::read_dir("/proc") else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(ns) = name.to_str() else { continue };
        if !ns.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Ok(raw) = fs::read(entry.path().join("cmdline")) {
            let joined = String::from_utf8_lossy(&raw).replace('\0', " ");
            if joined.contains("qs -c caelestia") {
                return true;
            }
        }
    }
    false
}

pub struct ThemeManager {
    pub theme_setting: String,
    pub custom_themes_dir: PathBuf,
    pub palette: ThemePalette,
    watch_path: Option<PathBuf>,
    last_mtime_ns: i128,
    last_theme_name: String,
    last_colors_target: Option<PathBuf>,
}

impl ThemeManager {
    fn omarchy_theme_dir() -> PathBuf {
        paths::omarchy_state_dir().join("current/theme")
    }

    fn omarchy_theme_name_file() -> PathBuf {
        paths::omarchy_state_dir().join("current/theme.name")
    }

    fn omarchy_colors_file() -> PathBuf {
        Self::omarchy_theme_dir().join("colors.toml")
    }

    fn caelestia_scheme_file() -> PathBuf {
        paths::xdg_state_home().join("caelestia/scheme.json")
    }

    pub fn new(theme_setting: &str, custom_themes_dir: PathBuf) -> Self {
        let mut mgr = Self {
            theme_setting: theme_setting.to_string(),
            custom_themes_dir,
            palette: ThemePalette::from_map("omarchy", &HashMap::new()),
            watch_path: None,
            last_mtime_ns: 0,
            last_theme_name: String::new(),
            last_colors_target: None,
        };
        mgr.reload();
        mgr
    }

    pub fn reload(&mut self) -> &ThemePalette {
        let mut theme_name = "omarchy".to_string();
        let mut raw_colors: HashMap<String, String> = HashMap::new();

        if self.theme_setting == "auto" {
            let caelestia_file = Self::caelestia_scheme_file();
            if caelestia_running() && caelestia_file.exists() {
                if let Ok(text) = fs::read_to_string(&caelestia_file)
                    && let Ok(scheme) = serde_json::from_str::<serde_json::Value>(&text)
                {
                    let cols_val = scheme.get("colours").or_else(|| scheme.get("colors"));
                    if let Some(obj) = cols_val.and_then(|v| v.as_object())
                        && !obj.is_empty()
                    {
                        let mut colours: HashMap<String, String> = HashMap::new();
                        for (k, v) in obj {
                            let s = v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
                            colours.insert(k.clone(), s.trim_start_matches('#').to_string());
                        }
                        let scheme_mode = scheme
                            .get("mode")
                            .and_then(|v| v.as_str())
                            .unwrap_or("dark")
                            .trim()
                            .to_lowercase();
                        let get_c = |k: &str, d: &str| colours.get(k).cloned().unwrap_or_else(|| d.to_string());
                        if scheme_mode != "light" {
                            let accent_dark = colours.get("accent").or_else(|| colours.get("primary")).cloned().unwrap_or_else(|| "9434b5".into());
                            let mut secondary_dark = colours.get("secondary").or_else(|| colours.get("tertiary")).cloned().unwrap_or_else(|| "6430ba".into());
                            if secondary_dark.eq_ignore_ascii_case(&accent_dark)
                                && let Some(t) = colours.get("tertiary")
                            {
                                secondary_dark = t.clone();
                            }
                            let dark_accent = colours.get("dark_accent").or_else(|| colours.get("primaryContainer")).cloned().unwrap_or_else(|| "431652".into());
                            raw_colors.insert("mode".into(), "dark".into());
                            raw_colors.insert("background".into(), format!("#{}", colours.get("surfaceContainerLowest").or_else(|| colours.get("background")).cloned().unwrap_or_else(|| "100d10".into())));
                            raw_colors.insert("darker_background".into(), format!("#{}", get_c("surfaceContainerLowest", "0e0c0e")));
                            raw_colors.insert("dark_background".into(), format!("#{}", get_c("surfaceContainer", "1d1b1d")));
                            raw_colors.insert("foreground".into(), format!("#{}", colours.get("onSurfaceVariant").or_else(|| colours.get("onBackground")).cloned().unwrap_or_else(|| "cec3cc".into())));
                            raw_colors.insert("bright_foreground".into(), format!("#{}", get_c("onSurface", "e7e1e4")));
                            raw_colors.insert("dark_foreground".into(), format!("#{}", get_c("outline", "978e96")));
                            raw_colors.insert("light_foreground".into(), format!("#{}", get_c("onSurfaceVariant", "cec3cc")));
                            raw_colors.insert("muted".into(), format!("#{}", get_c("secondaryContainer", "534856")));
                            raw_colors.insert("selection".into(), format!("#{}", get_c("surfaceContainerHigh", "2c292c")));
                            raw_colors.insert("accent".into(), format!("#{}", accent_dark));
                            raw_colors.insert("primary".into(), format!("#{}", accent_dark));
                            raw_colors.insert("secondary".into(), format!("#{}", secondary_dark));
                            raw_colors.insert("dark_accent".into(), format!("#{}", dark_accent));
                            raw_colors.insert("blue".into(), format!("#{}", secondary_dark));
                            raw_colors.insert("cyan".into(), format!("#{}", get_c("tertiary", &secondary_dark)));
                            raw_colors.insert("magenta".into(), format!("#{}", accent_dark));
                            raw_colors.insert("red".into(), format!("#{}", get_c("errorContainer", "93000a")));
                            raw_colors.insert("green".into(), format!("#{}", get_c("tertiaryContainer", "be8792")));
                            raw_colors.insert("yellow".into(), format!("#{}", get_c("primaryContainer", "a88cb1")));
                            raw_colors.insert("orange".into(), format!("#{}", get_c("secondaryContainer", "534856")));
                        } else {
                            let accent_light = colours.get("accent").or_else(|| colours.get("primary")).cloned().unwrap_or_else(|| "1e66f5".into());
                            let secondary_light = colours.get("secondary").or_else(|| colours.get("tertiary")).cloned().unwrap_or_else(|| "6430ba".into());
                            raw_colors.insert("mode".into(), "light".into());
                            raw_colors.insert("background".into(), format!("#{}", colours.get("background").or_else(|| colours.get("surfaceContainerLowest")).cloned().unwrap_or_else(|| "eff1f5".into())));
                            raw_colors.insert("lighter_background".into(), format!("#{}", get_c("surface", "f5f5f9")));
                            raw_colors.insert("dark_background".into(), format!("#{}", get_c("surfaceContainer", "e3e4e8")));
                            raw_colors.insert("foreground".into(), format!("#{}", get_c("onSurface", "4c4f69")));
                            raw_colors.insert("bright_foreground".into(), format!("#{}", get_c("onSurface", "1d1b20")));
                            raw_colors.insert("dark_foreground".into(), format!("#{}", get_c("outline", "79747e")));
                            raw_colors.insert("light_foreground".into(), format!("#{}", get_c("onSurfaceVariant", "49454f")));
                            raw_colors.insert("muted".into(), format!("#{}", get_c("outlineVariant", "acb0be")));
                            raw_colors.insert("selection".into(), format!("#{}", get_c("surfaceContainerHigh", "ccd0da")));
                            raw_colors.insert("accent".into(), format!("#{}", accent_light));
                            raw_colors.insert("primary".into(), format!("#{}", accent_light));
                            raw_colors.insert("secondary".into(), format!("#{}", secondary_light));
                            raw_colors.insert("dark_accent".into(), format!("#{}", get_c("primaryContainer", "dce0e8")));
                            raw_colors.insert("blue".into(), format!("#{}", secondary_light));
                            raw_colors.insert("cyan".into(), format!("#{}", get_c("tertiary", "179299")));
                            raw_colors.insert("magenta".into(), format!("#{}", get_c("tertiary", "ea76cb")));
                            raw_colors.insert("red".into(), format!("#{}", get_c("error", "d20f39")));
                            raw_colors.insert("green".into(), format!("#{}", get_c("tertiary", "40a02b")));
                            raw_colors.insert("yellow".into(), format!("#{}", get_c("secondary", "df8e1d")));
                            raw_colors.insert("orange".into(), format!("#{}", get_c("secondary", "d84e2b")));
                        }
                        let sname = scheme.get("name").and_then(|v| v.as_str()).unwrap_or("dynamic");
                        theme_name = format!("caelestia-{sname}");
                        self.watch_path = Some(caelestia_file.clone());
                        self.last_mtime_ns = stat_sig(&caelestia_file).map(|s| s.mtime_ns).unwrap_or(0);
                        self.last_colors_target = fs::canonicalize(&caelestia_file).ok();
                    }
                }
            }

            let colors_file = Self::omarchy_colors_file();
            if raw_colors.is_empty() && colors_file.exists() {
                self.watch_path = Some(colors_file.clone());
                self.last_mtime_ns = stat_sig(&colors_file).map(|s| s.mtime_ns).unwrap_or(0);
                self.last_colors_target = fs::canonicalize(&colors_file).ok();
                raw_colors = load_toml_string_map(&colors_file);
                let name_file = Self::omarchy_theme_name_file();
                if let Ok(n) = fs::read_to_string(&name_file) {
                    theme_name = n.trim().to_string();
                } else if let Ok(tgt) = fs::canonicalize(Self::omarchy_theme_dir())
                    && let Some(b) = tgt.file_name().and_then(|x| x.to_str())
                {
                    theme_name = b.to_string();
                }
            }
            self.last_theme_name = theme_name.clone();
        } else {
            let custom_file = self.custom_themes_dir.join(format!("{}.toml", self.theme_setting));
            let omarchy_file = paths::omarchy_path()
                .join("themes")
                .join(&self.theme_setting)
                .join("colors.toml");
            let direct = PathBuf::from(&self.theme_setting);

            let target = if direct.is_file() {
                Some(direct)
            } else if custom_file.is_file() {
                Some(custom_file)
            } else if omarchy_file.is_file() {
                Some(omarchy_file)
            } else {
                None
            };

            if let Some(tf) = target {
                self.watch_path = Some(tf.clone());
                self.last_mtime_ns = stat_sig(&tf).map(|s| s.mtime_ns).unwrap_or(0);
                raw_colors = load_toml_string_map(&tf);
                if let Ok(text) = fs::read_to_string(&tf)
                    && let Ok(v) = toml::from_str::<toml::Value>(&text)
                    && let Some(n) = v.get("name").and_then(|s| s.as_str())
                {
                    theme_name = n.to_string();
                } else {
                    theme_name = self.theme_setting.clone();
                }
            }
        }

        self.palette = ThemePalette::from_map(theme_name, &raw_colors);
        &self.palette
    }

    pub fn check_for_updates(&mut self) -> bool {
        let Some(ref watch_path) = self.watch_path else {
            return false;
        };
        if !watch_path.exists() {
            return false;
        }
        let mtime = stat_sig(watch_path).map(|s| s.mtime_ns).unwrap_or(0);
        let mut current_name = self.last_theme_name.clone();
        if self.theme_setting == "auto" {
            if watch_path == &Self::omarchy_colors_file() {
                if let Ok(n) = fs::read_to_string(Self::omarchy_theme_name_file()) {
                    current_name = n.trim().to_string();
                } else if let Ok(tgt) = fs::canonicalize(Self::omarchy_theme_dir())
                    && let Some(b) = tgt.file_name().and_then(|x| x.to_str())
                {
                    current_name = b.to_string();
                }
            } else if watch_path == &Self::caelestia_scheme_file()
                && let Ok(text) = fs::read_to_string(watch_path)
                && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
            {
                let n = v.get("name").and_then(|s| s.as_str()).unwrap_or("dynamic");
                current_name = format!("caelestia-{n}");
            }
        }
        let colors_target = fs::canonicalize(watch_path).ok();
        if mtime != self.last_mtime_ns
            || current_name != self.last_theme_name
            || colors_target != self.last_colors_target
        {
            self.last_mtime_ns = mtime;
            self.reload();
            return true;
        }
        false
    }
}

impl Default for ThemePalette {
    fn default() -> Self {
        Self::from_map("omarchy-default", &HashMap::new())
    }
}
