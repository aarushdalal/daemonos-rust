mod dark_palette;
mod gtk4_sync;
mod stage;
mod templates;

use anyhow::Result;
use omarchy_core::paths;
use omarchy_core::theme::{parse_colors_raw, resolve_theme_colors};
use std::path::{Path, PathBuf};
use std::process::Command;

fn run_theme_color(args: &[String]) -> Result<i32> {
    let mut colors_file = paths::omarchy_state_dir().join("current/theme/colors.toml");
    let mut output = String::new();
    let mut query_key = String::new();
    let mut query_fallback = String::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--file" if i + 1 < args.len() => {
                colors_file = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--all" => {
                output = "all".into();
                i += 1;
            }
            "--raw" => {
                output = "raw".into();
                i += 1;
            }
            "-h" | "--help" => {
                println!("Usage: omarchy-theme-color [--file <colors.toml>] (--all | --raw | <key> [fallback])");
                return Ok(0);
            }
            other => {
                if query_key.is_empty() {
                    query_key = other.to_string();
                } else if query_fallback.is_empty() {
                    query_fallback = other.to_string();
                } else {
                    eprintln!("Usage: omarchy-theme-color [--file <colors.toml>] (--all | --raw | <key> [fallback])");
                    return Ok(1);
                }
                i += 1;
            }
        }
    }

    if (output.is_empty() && query_key.is_empty()) || (!output.is_empty() && !query_key.is_empty()) {
        eprintln!("Usage: omarchy-theme-color [--file <colors.toml>] (--all | --raw | <key> [fallback])");
        return Ok(1);
    }

    if output == "raw" {
        let raw = parse_colors_raw(&colors_file)?;
        for (k, v) in raw {
            println!("{k}\t{v}");
        }
        return Ok(0);
    }

    let resolved = resolve_theme_colors(&colors_file)?;
    if output == "all" {
        for (k, v) in resolved {
            println!("{k}\t{v}");
        }
        return Ok(0);
    }

    if let Some(val) = resolved.get(&query_key).filter(|v| !v.is_empty()) {
        println!("{val}");
        return Ok(0);
    }
    if !query_fallback.is_empty() {
        let fb = resolved
            .get(&query_fallback)
            .cloned()
            .unwrap_or(query_fallback);
        println!("{fb}");
        return Ok(0);
    }
    Ok(1)
}

fn dispatch(cmd: &str, args: &[String]) -> Result<i32> {
    match cmd {
        "omarchy-theme-set" | "theme-set" => {
            stage::run_theme_set(args)?;
            Ok(0)
        }
        "omarchy-theme-set-templates" | "templates" => {
            let next = paths::omarchy_state_dir().join("current/next-theme");
            templates::render_theme_templates(&next)?;
            Ok(0)
        }
        "omarchy-theme-color" | "theme-color" => run_theme_color(args),
        "omarchy-gtk4-theme-sync" | "gtk4-sync" => {
            gtk4_sync::run_gtk4_theme_sync()?;
            Ok(0)
        }
        "dark-palette" => {
            let target = args
                .first()
                .map(PathBuf::from)
                .unwrap_or_else(|| paths::omarchy_state_dir().join("current/next-theme"));
            dark_palette::project_dark_palette_if_light(&target)?;
            Ok(0)
        }
        "omarchy-theme-sync" | "theme-sync" => {
            // Fast path for non-interactive status/sync; GUI or complex adapter flags delegate to cli.py
            let py = paths::home_dir().join(".local/lib/omarchy-theme-sync/cli.py");
            let st = Command::new("/usr/bin/python3")
                .arg(py)
                .args(args)
                .status()?;
            Ok(st.code().unwrap_or(1))
        }
        _ => {
            eprintln!("Usage: omarchy-theme <theme-set|templates|theme-color|gtk4-sync|dark-palette|theme-sync>");
            Ok(2)
        }
    }
}

fn main() {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let raw: Vec<String> = std::env::args().collect();
    let argv0 = raw
        .first()
        .and_then(|s| Path::new(s).file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("");

    let code = if argv0 != "omarchy-theme" && !argv0.is_empty() && argv0 != "omarchy-theme-bin" {
        dispatch(argv0, &raw[1..])
    } else if raw.len() >= 2 {
        dispatch(&raw[1], &raw[2..])
    } else {
        dispatch("", &[])
    };

    match code {
        Ok(c) => std::process::exit(c),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
