use anyhow::Result;
use base64::Engine;
use omarchy_core::io::{atomic_write_str, FileLock};
use omarchy_core::ipc::{qs_ipc_call, send_notification};
use omarchy_core::paths;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::dark_palette::project_dark_palette_if_light;
use crate::templates::render_theme_templates;

const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "gif", "bmp", "webp"];
const DENIED_INSTALLED: &[&str] = &[
    "alacritty.toml",
    "foot.ini",
    "ghostty.conf",
    "kitty.conf",
    "vscode.json",
];

fn normalize_name(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut prev_dash = false;
    for ch in value.trim().to_lowercase().chars() {
        if ch.is_whitespace() || matches!(ch, '_' | '—' | '–' | '-') {
            if !prev_dash {
                out.push('-');
                prev_dash = true;
            }
        } else {
            out.push(ch);
            prev_dash = false;
        }
    }
    out
}

fn resolve_theme_slug(input: &str) -> String {
    let names_path = paths::omarchy_config_dir().join("theme-names.json");
    if let Ok(raw) = fs::read_to_string(&names_path) {
        if let Ok(labels) = serde_json::from_str::<HashMap<String, String>>(&raw) {
            if labels.contains_key(input) {
                return sanitize_slug(input);
            }
            let target = normalize_name(input);
            let mut matches = Vec::new();
            for (slug, title) in &labels {
                if normalize_name(title) == target {
                    matches.push(slug.as_str());
                }
            }
            if matches.len() == 1 {
                return sanitize_slug(matches[0]);
            }
        }
    }
    sanitize_slug(input)
}

fn sanitize_slug(input: &str) -> String {
    // Strip <...> tags, lowercase, replace spaces with '-'
    let mut no_tags = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => no_tags.push(ch),
            _ => {}
        }
    }
    no_tags
        .trim()
        .to_lowercase()
        .replace(' ', "-")
}

fn copy_dir_recursive_safe(src: &Path, dst: &Path, skip_backgrounds_symlink: bool) -> Result<()> {
    if !src.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let p = entry.path();
        let name = entry.file_name();
        let target = dst.join(&name);

        // Symlink backgrounds/ for trusted themes to avoid copying tens of MBs on every switch.
        if skip_backgrounds_symlink && name == "backgrounds" && p.is_dir() {
            let _ = fs::remove_dir_all(&target);
            let _ = fs::remove_file(&target);
            if symlink(&p, &target).is_ok() {
                continue;
            }
        }

        if p.is_dir() {
            copy_dir_recursive_safe(&p, &target, false)?;
        } else if p.is_file() {
            fs::copy(&p, &target)?;
        }
    }
    Ok(())
}

fn stage_installed_dir(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let p = entry.path();
        let meta = fs::symlink_metadata(&p)?;
        if meta.file_type().is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if meta.is_dir() {
            stage_installed_dir(&p, &target)?;
        } else if meta.is_file() {
            fs::copy(&p, &target)?;
        }
    }
    Ok(())
}

fn is_denied_installed_file(name: &str) -> bool {
    name.ends_with(".lua") || DENIED_INSTALLED.contains(&name)
}

fn stage_installed_theme(source: &Path, next_theme: &Path, ignored: &mut Vec<String>) -> Result<()> {
    if !source.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let p = entry.path();
        let meta = fs::symlink_metadata(&p)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if meta.file_type().is_symlink() || is_denied_installed_file(&name) {
            let lower = name.to_ascii_lowercase();
            if !(lower.starts_with("readme")
                || lower.starts_with("license")
                || lower.starts_with("changelog")
                || lower.ends_with(".md")
                || lower.ends_with(".txt"))
            {
                ignored.push(name);
            }
        } else if meta.is_dir() {
            stage_installed_dir(&p, &next_theme.join(&name))?;
        } else if meta.is_file() {
            fs::copy(&p, &next_theme.join(&name))?;
        }
    }

    if !next_theme.join("colors.toml").is_file() {
        let alacritty = source.join("alacritty.toml");
        if alacritty.is_file() && !fs::symlink_metadata(&alacritty)?.file_type().is_symlink() {
            let tmp = paths::xdg_runtime_dir().join(format!("omarchy-alacritty-{}", std::process::id()));
            let _ = fs::create_dir_all(&tmp);
            let _ = fs::copy(&alacritty, tmp.join("alacritty.toml"));
            let _ = Command::new("omarchy-theme-colors-from-alacritty")
                .arg(&tmp)
                .status();
            if tmp.join("colors.toml").is_file() {
                let _ = fs::copy(tmp.join("colors.toml"), next_theme.join("colors.toml"));
            }
            let _ = fs::remove_dir_all(&tmp);
        }
    }
    Ok(())
}

fn choose_theme_background(theme_name: &str, current_theme: &Path, current_bg_link: &Path) -> Option<PathBuf> {
    let mut backgrounds: Vec<PathBuf> = Vec::new();
    let user_bg_dir = paths::omarchy_config_dir().join("backgrounds").join(theme_name);
    let theme_bg_dir = current_theme.join("backgrounds");

    for dir in [user_bg_dir, theme_bg_dir] {
        if let Ok(entries) = fs::read_dir(&dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_file() {
                    if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
                        if IMAGE_EXTS.contains(&ext.to_ascii_lowercase().as_str()) {
                            backgrounds.push(p);
                        }
                    }
                }
            }
        }
    }
    backgrounds.sort();
    if backgrounds.is_empty() {
        return None;
    }

    let current = fs::read_link(current_bg_link).ok();
    if let Some(cur) = current {
        if let Some(pos) = backgrounds.iter().position(|b| b == &cur) {
            return Some(backgrounds[(pos + 1) % backgrounds.len()].clone());
        }
    }
    Some(backgrounds[0].clone())
}

fn transition_grace_ms() -> u64 {
    let reduced = fs::read_to_string(paths::omarchy_state_dir().join("reduced-motion"))
        .map(|s| s.trim() == "true")
        .unwrap_or(false);
    if reduced {
        return 100;
    }
    let mode = fs::read_to_string(paths::omarchy_state_dir().join("theme-transition-mode"))
        .unwrap_or_default();
    let dur = match mode.trim().to_ascii_lowercase().as_str() {
        "aurora-flow" => 700,
        "ink-spread" => 650,
        "prism-shift" => 550,
        "liquid-transform" | "atmospheric-fade" => 600,
        "material-repaint" => 750,
        "reality-shift" => 500,
        _ => 420,
    };
    dur + 180
}

fn ping_owe_daemon_fast() {
    let sock = paths::xdg_runtime_dir().join("owe/owed.sock");
    if sock.exists() {
        if let Ok(mut stream) = UnixStream::connect(&sock) {
            let _ = stream.write_all(b"{\"cmd\":\"refresh\"}\n");
        }
    }
}

fn run_post_transition_pipeline(theme_name: &str, delay_ms: u64) {
    if delay_ms > 0 {
        std::thread::sleep(Duration::from_millis(delay_ms));
    }
    unsafe {
        libc::nice(10);
    }

    // Run theme-set hooks after GPU transition completes so 60 FPS shader never stalls.
    let _ = Command::new("omarchy-hook")
        .args(["theme-set", theme_name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    let post_cmds: Vec<String> = vec![
        "omarchy-restart-terminal".into(),
        "omarchy-restart-hyprctl".into(),
        "omarchy-restart-btop".into(),
        "omarchy-restart-opencode".into(),
        "omarchy-restart-helix".into(),
        "omarchy-theme-set-foot".into(),
        "omarchy-theme-set-tmux".into(),
        paths::home_dir()
            .join(".local/bin/omarchy-theme-set-gnome")
            .to_string_lossy()
            .into_owned(),
        "omarchy-theme-set-pi".into(),
        "omarchy-theme-set-claude".into(),
        "omarchy-theme-set-browser".into(),
        "omarchy-theme-set-vscode".into(),
        "omarchy-theme-set-obsidian".into(),
        "omarchy-theme-set-keyboard".into(),
    ];

    let children: Vec<_> = post_cmds
        .into_iter()
        .filter_map(|cmd| {
            Command::new(cmd)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok()
        })
        .collect();
    for mut ch in children {
        let _ = ch.wait();
    }

    let _ = Command::new("omarchy-theme-switcher")
        .arg("--preload")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("omarchy-theme-bg-cache")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

pub fn run_theme_set(raw_args: &[String]) -> Result<()> {
    if raw_args.first().map(|s| s.as_str()) == Some("--post-transition") {
        let theme_name = raw_args.get(1).map(|s| s.as_str()).unwrap_or("");
        let delay_ms = raw_args.get(2).and_then(|s| s.parse().ok()).unwrap_or(850);
        run_post_transition_pipeline(theme_name, delay_ms);
        return Ok(());
    }

    let Some(input) = raw_args.first() else {
        println!("Usage: omarchy-theme-set <theme-name>");
        std::process::exit(1);
    };

    let theme_name = resolve_theme_slug(input);
    if theme_name.is_empty() || theme_name.starts_with('.') || theme_name.contains('/') {
        anyhow::bail!("Invalid theme name: {input}");
    }

    let headless = std::env::var("OMARCHY_THEME_HEADLESS").ok().as_deref() == Some("1")
        || std::env::var("OMARCHY_THEME_OFFLINE").ok().as_deref() == Some("1");
    let skip_bg = std::env::var("OMARCHY_THEME_SKIP_BACKGROUND").ok().as_deref() == Some("1");

    let stock_theme = paths::omarchy_path().join("themes").join(&theme_name);
    let user_theme = paths::omarchy_config_dir().join("themes").join(&theme_name);
    if !stock_theme.is_dir() && !user_theme.is_dir() {
        anyhow::bail!("Theme '{theme_name}' does not exist");
    }

    let state_current = paths::omarchy_state_dir().join("current");
    let current_theme = state_current.join("theme");
    let next_theme = state_current.join("next-theme");
    let current_bg_link = state_current.join("background");
    let lock_path = paths::xdg_runtime_dir().join("omarchy-theme-set.lock");

    let lock = FileLock::acquire_blocking(&lock_path)?;

    let _ = fs::remove_dir_all(&next_theme);
    fs::create_dir_all(&next_theme)?;

    // Official theme first
    copy_dir_recursive_safe(&stock_theme, &next_theme, true)?;

    // User theme overlay
    let user_is_repo = fs::symlink_metadata(&user_theme)
        .map(|m| !m.file_type().is_symlink())
        .unwrap_or(false)
        && user_theme.join(".git").is_dir();
    let mut ignored = Vec::new();
    if user_is_repo {
        stage_installed_theme(&user_theme, &next_theme, &mut ignored)?;
        if !ignored.is_empty() {
            eprintln!("Ignored in {}: {}", user_theme.display(), ignored.join(" "));
            eprintln!("A theme installed from a git repo cannot supply Lua, a terminal config, or vscode.json.");
        }
    } else {
        copy_dir_recursive_safe(&user_theme, &next_theme, true)?;
    }

    if !next_theme.join("colors.toml").is_file() && next_theme.join("alacritty.toml").is_file() {
        let _ = Command::new("omarchy-theme-colors-from-alacritty")
            .arg(&next_theme)
            .status();
    }

    project_dark_palette_if_light(&next_theme)?;
    render_theme_templates(&next_theme)?;

    // Atomic swap into current/theme
    let prev_tmp = state_current.join(format!(".prev-theme.{}", std::process::id()));
    let _ = fs::remove_dir_all(&prev_tmp);
    if current_theme.exists() {
        let _ = fs::rename(&current_theme, &prev_tmp);
    }
    fs::rename(&next_theme, &current_theme)?;
    let _ = fs::remove_dir_all(&prev_tmp);

    atomic_write_str(&state_current.join("theme.name"), &format!("{theme_name}\n"))?;

    let colors_payload = fs::read(current_theme.join("colors.toml"))
        .map(|b| base64::engine::general_purpose::STANDARD.encode(b))
        .unwrap_or_default();
    let shell_payload = fs::read(current_theme.join("shell.toml"))
        .map(|b| base64::engine::general_purpose::STANDARD.encode(b))
        .unwrap_or_default();

    if headless {
        if !skip_bg {
            if let Some(bg) = choose_theme_background(&theme_name, &current_theme, &current_bg_link) {
                let _ = fs::remove_file(&current_bg_link);
                let _ = symlink(&bg, &current_bg_link);
            }
        }
    } else if skip_bg {
        let _ = qs_ipc_call(
            &["shell", "applyTheme", &colors_payload, &shell_payload],
            Duration::from_secs(2),
        );
    } else if let Some(bg) = choose_theme_background(&theme_name, &current_theme, &current_bg_link) {
        let _ = fs::remove_file(&current_bg_link);
        let _ = symlink(&bg, &current_bg_link);
        let bg_str = bg.to_string_lossy().into_owned();
        if qs_ipc_call(
            &[
                "background",
                "themeTransition",
                "",
                &bg_str,
                &bg_str,
                &colors_payload,
                &shell_payload,
            ],
            Duration::from_secs(2),
        )
        .is_err()
        {
            let _ = qs_ipc_call(
                &["shell", "applyTheme", &colors_payload, &shell_payload],
                Duration::from_secs(2),
            );
        }
    } else {
        send_notification(None, "Omarchy Theme", "No background was found for theme", 2000);
        let _ = qs_ipc_call(
            &["shell", "applyTheme", &colors_payload, &shell_payload],
            Duration::from_secs(2),
        );
    }

    lock.unlock();

    if !headless {
        // Lightweight non-blocking OWE ping only; heavy hooks wait until GPU transition completes.
        ping_owe_daemon_fast();
        let delay_ms = transition_grace_ms();
        let exe = std::env::current_exe()?;
        let mut cmd = Command::new(exe);
        cmd.args([
            "theme-set",
            "--post-transition",
            &theme_name,
            &delay_ms.to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        unsafe {
            use std::os::unix::process::CommandExt;
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let _ = cmd.spawn();
    }

    Ok(())
}
