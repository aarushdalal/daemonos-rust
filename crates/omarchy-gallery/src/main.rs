mod index;
mod manager;
mod menu_images;
mod switcher;
mod thumbs;

use anyhow::Result;
use std::path::Path;

use crate::index::GalleryIndexCache;
use crate::menu_images::{run_menu_images, MenuImagesArgs};
use crate::switcher::{
    run_bg_switcher, run_experimental_wallpaper_picker, run_prewarm, run_theme_list,
    run_theme_picker, run_theme_switcher,
};

fn parse_switcher_args(args: &[String]) -> (String, String, bool, bool) {
    let mut mode = "groups".to_string();
    let mut group = String::new();
    let mut prepare_only = false;
    let mut preload = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--mode" if i + 1 < args.len() => {
                mode = args[i + 1].clone();
                i += 2;
            }
            "--group" if i + 1 < args.len() => {
                group = args[i + 1].clone();
                i += 2;
            }
            "--prepare-only" => {
                prepare_only = true;
                i += 1;
            }
            "--preload" => {
                preload = true;
                i += 1;
            }
            _ => i += 1,
        }
    }
    (mode, group, prepare_only, preload)
}

fn parse_menu_images_args(args: &[String]) -> MenuImagesArgs {
    let mut out = MenuImagesArgs::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--selected" if i + 1 < args.len() => {
                out.selected = args[i + 1].clone();
                i += 2;
            }
            "--delay-ms" if i + 1 < args.len() => {
                out.delay_ms = args[i + 1].parse().unwrap_or(0);
                i += 2;
            }
            "--print-name" => {
                out.print_name = true;
                i += 1;
            }
            "--show-labels" => {
                out.show_labels = true;
                i += 1;
            }
            "--filterable" => {
                out.filterable = true;
                i += 1;
            }
            "--lazy-thumbnails" => {
                out.lazy_thumbnails = true;
                i += 1;
            }
            "--prepare-only" => {
                out.prepare_only = true;
                i += 1;
            }
            "--preload" => {
                out.preload = true;
                i += 1;
            }
            "--cache-only" => {
                out.cache_only = true;
                i += 1;
            }
            "--rows-only" => {
                out.rows_only = true;
                i += 1;
            }
            "--worker" => {
                out.worker = true;
                i += 1;
            }
            other if !other.starts_with('-') => {
                out.dirs.push(other.to_string());
                i += 1;
            }
            _ => i += 1,
        }
    }
    out
}

fn dispatch(cmd: &str, args: &[String]) -> Result<i32> {
    match cmd {
        "omarchy-theme-picker" | "theme-picker" => {
            run_theme_picker(args)?;
            Ok(0)
        }
        "omarchy-theme-switcher" | "theme-switcher" => {
            let (mode, group, prepare_only, preload) = parse_switcher_args(args);
            if let Some(slug) = run_theme_switcher(&mode, &group, prepare_only, preload)? {
                println!("{slug}");
            }
            Ok(0)
        }
        "omarchy-theme-bg-switcher" | "bg-switcher" => {
            let all = args.iter().any(|a| a == "--all");
            let prepare_only = args.iter().any(|a| a == "--prepare-only");
            if let Some(choice) = run_bg_switcher(all, prepare_only)? {
                println!("{choice}");
            }
            Ok(0)
        }
        "omarchy-menu-images" | "menu-images" => {
            let parsed = parse_menu_images_args(args);
            if let Some(choice) = run_menu_images(parsed)? {
                println!("{choice}");
            }
            Ok(0)
        }
        "experimental-wallpaper-picker" | "wallpaper-picker" => {
            run_experimental_wallpaper_picker()?;
            Ok(0)
        }
        "omarchy-theme-list" | "theme-list" => {
            run_theme_list()?;
            Ok(0)
        }
        "resolve-name" => {
            let val = args.first().map(|s| s.as_str()).unwrap_or("");
            let idx = GalleryIndexCache::load()?;
            println!("{}", idx.resolve_name(val)?);
            Ok(0)
        }
        "prewarm" => {
            let limit = args.first().and_then(|s| s.parse().ok());
            run_prewarm(limit)?;
            Ok(0)
        }
        "manager-request" | "--request" => {
            let payload = args.first().map(|s| s.as_str()).unwrap_or("-");
            manager::handle_manager_request(payload)
        }
        _ => {
            eprintln!("Usage: omarchy-gallery <theme-picker|theme-switcher|bg-switcher|menu-images|wallpaper-picker|theme-list|resolve-name|prewarm|manager-request>");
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

    let code = if argv0 != "omarchy-gallery" && !argv0.is_empty() && argv0 != "omarchy-gallery-bin" {
        dispatch(argv0, &raw[1..])
    } else if raw.len() >= 2 && raw[1] == "--request" {
        dispatch("manager-request", &raw[2..])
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

#[cfg(test)]
mod tests {
    use crate::index::GalleryIndex;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn gallery_index_resolve_and_hidden_defaults() {
        let mut idx = GalleryIndex::default();
        idx.names.insert("custom-art".into(), "Albedo — Moonlit Citadel".into());
        assert_eq!(idx.resolve_name("Albedo — Moonlit Citadel").unwrap(), "custom-art");
        assert_eq!(idx.resolve_name("custom-art").unwrap(), "custom-art");

        let ns = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let tmp = std::env::temp_dir().join(format!("omarchy-gal-test-{ns}"));
        fs::create_dir_all(tmp.join("solitude")).unwrap();
        fs::create_dir_all(tmp.join("catppuccin")).unwrap();
        idx.allowlist = Some(vec!["solitude".into()]);
        let hidden = idx.hidden_defaults(&tmp);
        assert!(hidden.contains("catppuccin"));
        assert!(!hidden.contains("solitude"));
        let _ = fs::remove_dir_all(&tmp);
    }
}
