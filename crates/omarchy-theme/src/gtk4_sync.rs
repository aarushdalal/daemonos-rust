use anyhow::{bail, Result};
use omarchy_core::io::atomic_write_str;
use omarchy_core::paths;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

const START: &str = "/* BEGIN OMARCHY GTK4 VARIABLES */";
const END: &str = "/* END OMARCHY GTK4 VARIABLES */";

fn strip_managed_block(source: &str) -> String {
    if let Some(start_idx) = source.find(START) {
        if let Some(end_rel) = source[start_idx..].find(END) {
            let end_idx = start_idx + end_rel + END.len();
            let rest = source[end_idx..].trim_start_matches(char::is_whitespace);
            return format!("{}{}", &source[..start_idx], rest);
        }
    }
    source.to_string()
}

fn parse_definitions(source: &str) -> HashMap<String, String> {
    let mut defs = HashMap::new();
    for line in source.lines() {
        let t = line.trim();
        let Some(rest) = t.strip_prefix("@define-color") else {
            continue;
        };
        let rest = rest.trim();
        let Some(semi) = rest.find(';') else {
            continue;
        };
        let body = rest[..semi].trim();
        let mut parts = body.splitn(2, char::is_whitespace);
        let Some(name) = parts.next() else {
            continue;
        };
        let Some(val) = parts.next() else {
            continue;
        };
        if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            defs.insert(name.to_string(), val.trim().to_string());
        }
    }
    defs
}

fn resolve_colour<'a>(
    defs: &'a HashMap<String, String>,
    name: &str,
    fallback: Option<&'a str>,
    depth: usize,
) -> Result<&'a str> {
    if depth > 16 {
        bail!("Cyclic GTK colour alias: {name}");
    }
    let Some(val) = defs.get(name) else {
        return fallback.ok_or_else(|| anyhow::anyhow!("GTK palette is missing {name}"));
    };
    let val = val.trim();
    if let Some(alias) = val.strip_prefix('@') {
        return resolve_colour(defs, alias, fallback, depth + 1);
    }
    if val.len() == 7 && val.starts_with('#') && val[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(val);
    }
    bail!("Unsupported GTK colour: {name}");
}

pub fn render_css(source: &str) -> Result<String> {
    let mut cleaned = strip_managed_block(source);
    let defs = parse_definitions(&cleaned);

    let window_bg = resolve_colour(&defs, "window_bg_color", None, 0)?;
    let window_fg = resolve_colour(&defs, "window_fg_color", None, 0)?;
    let header_bg = resolve_colour(&defs, "headerbar_bg_color", Some(window_bg), 0)?;
    let sidebar_bg = resolve_colour(&defs, "sidebar_bg_color", Some(window_bg), 0)?;

    let entries = [
        ("accent-bg-color", resolve_colour(&defs, "accent_bg_color", None, 0)?),
        ("accent-fg-color", resolve_colour(&defs, "accent_fg_color", None, 0)?),
        ("accent-color", resolve_colour(&defs, "accent_color", None, 0)?),
        ("window-bg-color", window_bg),
        ("window-fg-color", window_fg),
        ("view-bg-color", resolve_colour(&defs, "view_bg_color", Some(window_bg), 0)?),
        ("view-fg-color", resolve_colour(&defs, "view_fg_color", Some(window_fg), 0)?),
        ("headerbar-bg-color", header_bg),
        ("headerbar-fg-color", resolve_colour(&defs, "headerbar_fg_color", Some(window_fg), 0)?),
        ("headerbar-backdrop-color", header_bg),
        ("headerbar-border-color", window_fg),
        ("sidebar-bg-color", sidebar_bg),
        ("sidebar-fg-color", resolve_colour(&defs, "sidebar_fg_color", Some(window_fg), 0)?),
        ("sidebar-backdrop-color", sidebar_bg),
        ("sidebar-border-color", "rgb(0 0 0 / 15%)"),
        ("secondary-sidebar-bg-color", sidebar_bg),
        ("secondary-sidebar-fg-color", window_fg),
        ("secondary-sidebar-backdrop-color", sidebar_bg),
        ("secondary-sidebar-border-color", "rgb(0 0 0 / 15%)"),
        ("popover-bg-color", resolve_colour(&defs, "popover_bg_color", Some(window_bg), 0)?),
        ("popover-fg-color", resolve_colour(&defs, "popover_fg_color", Some(window_fg), 0)?),
        ("dialog-bg-color", resolve_colour(&defs, "popover_bg_color", Some(window_bg), 0)?),
        ("dialog-fg-color", resolve_colour(&defs, "popover_fg_color", Some(window_fg), 0)?),
        ("card-bg-color", resolve_colour(&defs, "card_bg_color", Some(window_bg), 0)?),
        ("card-fg-color", resolve_colour(&defs, "card_fg_color", Some(window_fg), 0)?),
    ];

    cleaned = cleaned.replace(
        "@define-color theme_selected_fg_color @primary;",
        "@define-color theme_selected_fg_color @accent_fg_color;",
    );

    let mut block = String::from(START);
    block.push_str("\n:root {\n");
    for (k, v) in entries {
        block.push_str(&format!("  --{k}: {v};\n"));
    }
    block.push_str("}\n");
    block.push_str(END);
    block.push('\n');

    Ok(format!("{}\n\n{block}", cleaned.trim_end()))
}

pub fn run_gtk4_theme_sync() -> Result<()> {
    let config = paths::xdg_config_home();
    let gtk_css = config.join("gtk-4.0/gtk.css");
    if !gtk_css.is_file() {
        return Ok(());
    }
    let state = paths::omarchy_state_dir();
    let _lock = omarchy_core::io::FileLock::acquire_blocking(&state.join("gtk4-sync.lock"))?;

    let palette = config.join("gtk-4.0/omarchy-palette.css");
    let root_import = "/* Omarchy live palette: keep this import stable. */\n@import \"omarchy-palette.css\";\n@import \"nautilus-glass.css\";\n";
    let gtk_text = fs::read_to_string(&gtk_css)?;
    let source = if gtk_text.contains("@import \"omarchy-palette.css\";") && palette.is_file() {
        fs::read_to_string(&palette)?
    } else {
        gtk_text.clone()
    };

    let rendered = render_css(&source)?;
    let palette_changed = fs::read_to_string(&palette).ok().as_deref() != Some(&rendered);
    if palette_changed {
        atomic_write_str(&palette, &rendered)?;
    }
    let migrated = gtk_text != root_import;
    if migrated {
        atomic_write_str(&gtk_css, root_import)?;
    }

    if let Ok(out) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
    {
        if !String::from_utf8_lossy(&out.stdout).contains("prefer-dark") {
            let _ = Command::new("gsettings")
                .args(["set", "org.gnome.desktop.interface", "color-scheme", "prefer-dark"])
                .status();
        }
    }

    let adaptive = paths::omarchy_config_dir().join("icons/adaptive.py");
    if adaptive.is_file() && (palette_changed || migrated) {
        let _ = Command::new("/usr/bin/python3")
            .arg("-c")
            .arg("import runpy, sys; runpy.run_path(sys.argv[1])['sync'](sys.stdin.read())")
            .arg(&adaptive)
            .stdin(Stdio::piped())
            .spawn()
            .and_then(|mut c| {
                use std::io::Write;
                if let Some(mut s) = c.stdin.take() {
                    let _ = s.write_all(rendered.as_bytes());
                }
                c.wait()
            });
    }

    if migrated {
        println!("GTK palette bridge installed.");
    }
    Ok(())
}

#[allow(dead_code)]
fn _unused(_p: &Path) {}
