use crate::catalog::{GROUPS, MODES, THEMES};
use crate::config::Config;
use std::io::Write;
use std::process::{Command, Stdio};

struct Row {
    icon: &'static str,
    label: String,
    detail: &'static str,
    token: String,
}

fn choose(title: &str, rows: &[Row]) -> Option<String> {
    let mut input = String::new();
    for r in rows {
        input.push_str(&format!("{}\t{}\t{}\n", r.icon, r.label, r.detail));
    }

    let mut child = Command::new("omarchy-menu-select")
        .args([title, "--", "--width", "780", "--height", "520"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.as_bytes());
    }
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    let selected = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if selected.is_empty() {
        return None;
    }

    for r in rows {
        if selected == r.label
            || selected == format!("{}\t{}", r.label, r.detail)
            || selected == format!("{}\t{}", r.icon, r.label)
            || selected == format!("{}\t{}\t{}", r.icon, r.label, r.detail)
        {
            return Some(r.token.clone());
        }
    }
    None
}

fn run_cmd(prog: &str, args: &[&str]) -> i32 {
    Command::new(prog)
        .args(args)
        .status()
        .map(|s| s.code().unwrap_or(1))
        .unwrap_or(1)
}

fn current_general_state() -> (String, String, bool) {
    let cfg = Config::try_load(&Config::config_file()).unwrap_or_default();
    (cfg.mode, cfg.theme, cfg.rotation)
}

fn browse(group: &str, preview: bool) -> bool {
    loop {
        let (current, _, _) = current_general_state();
        let mut rows: Vec<Row> = MODES
            .iter()
            .filter(|m| group == "all" || m.collection == group)
            .map(|m| Row {
                icon: m.icon,
                label: if m.key == current {
                    format!("{}  ✓", m.label)
                } else {
                    m.label.to_string()
                },
                detail: m.detail,
                token: m.key.to_string(),
            })
            .collect();
        rows.push(Row {
            icon: "󰁍",
            label: "Back".to_string(),
            detail: "Return to Screensaver Studio",
            token: "back".to_string(),
        });

        let group_label = GROUPS
            .iter()
            .find(|g| g.key == group)
            .map(|g| g.label)
            .unwrap_or("All Screensavers");
        let title = if preview {
            format!("Preview · {group_label}")
        } else {
            group_label.to_string()
        };

        let Some(mode) = choose(&title, &rows) else {
            return false;
        };
        if mode == "back" {
            return false;
        }
        if preview {
            run_cmd("omarchy-screensaver-preview", &[&mode, "12"]);
            continue;
        }
        if run_cmd("omarchy-screensaver-select", &["mode", &mode]) == 0 {
            return true;
        }
    }
}

pub fn run_browser(args: &[String]) -> i32 {
    let page = args.first().map(String::as_str).unwrap_or("");
    if matches!(page, "--themes" | "themes") {
        let rows: Vec<Row> = THEMES
            .iter()
            .map(|t| Row {
                icon: "󰏘",
                label: t.label.to_string(),
                detail: t.detail,
                token: t.key.to_string(),
            })
            .collect();
        if let Some(theme) = choose("Colour Palette", &rows) {
            run_cmd("omarchy-screensaver-select", &["theme", &theme]);
        }
        return 0;
    }

    if matches!(page, "--preview-picker" | "preview-picker") {
        browse("all", true);
        return 0;
    }

    if GROUPS.iter().any(|g| g.key == page) {
        browse(page, false);
        return 0;
    }

    loop {
        let (current, theme_name, rotation) = current_general_state();
        let mut ordered: Vec<_> = MODES.iter().collect();
        ordered.sort_by_key(|m| m.key != current);

        let mut rows: Vec<Row> = ordered
            .into_iter()
            .map(|m| Row {
                icon: m.icon,
                label: if m.key == current {
                    format!("{}  ✓", m.label)
                } else {
                    m.label.to_string()
                },
                detail: m.detail,
                token: format!("mode:{}", m.key),
            })
            .collect();

        rows.push(Row {
            icon: "󱄄",
            label: "Preview Screensavers".to_string(),
            detail: "Try any design for 12 seconds without selecting",
            token: "preview".to_string(),
        });
        rows.push(Row {
            icon: "󰏘",
            label: if theme_name == "auto" {
                "Follow Desktop Colours  ✓".to_string()
            } else {
                "Follow Desktop Colours".to_string()
            },
            detail: "Keep every scene matched to your active desktop palette",
            token: "desktop-colours".to_string(),
        });
        rows.push(Row {
            icon: "󰑖",
            label: format!("Auto-Rotation · {}", if rotation { "On" } else { "Off" }),
            detail: "Cycle through your configured rotation list",
            token: "rotation".to_string(),
        });
        rows.push(Row {
            icon: "󰐥",
            label: "Start Selected Screensaver".to_string(),
            detail: "Open your selection fullscreen",
            token: "start".to_string(),
        });
        rows.push(Row {
            icon: "⚙",
            label: "Settings".to_string(),
            detail: "Open screensaver settings",
            token: "settings".to_string(),
        });

        let Some(action) = choose("Choose Screensaver · type a name to search", &rows) else {
            return 0;
        };

        if let Some(mode) = action.strip_prefix("mode:") {
            if run_cmd("omarchy-screensaver-select", &["mode", mode]) == 0 {
                return 0;
            }
        } else {
            match action.as_str() {
                "preview" => {
                    browse("all", true);
                }
                "desktop-colours" => {
                    if run_cmd("omarchy-screensaver-select", &["theme", "auto"]) == 0 {
                        return 0;
                    }
                }
                "rotation" => {
                    run_cmd("omarchy-screensaver-select", &["rotation", "toggle"]);
                }
                "start" => {
                    run_cmd("omarchy-launch-screensaver", &["force"]);
                    return 0;
                }
                "settings" => {
                    let cfg_str = Config::config_file().to_string_lossy().into_owned();
                    run_cmd("omarchy-launch-config-editor", &[&cfg_str]);
                    return 0;
                }
                _ => {}
            }
        }
    }
}
