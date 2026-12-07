use anyhow::Result;
use omarchy_core::io::atomic_write_str;
use omarchy_core::paths;
use omarchy_core::theme::{hex_to_rgb_csv, mix_hex, parse_hex_rgb, resolve_theme_colors};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn resolve_theme_ref<'a>(
    colors: &'a BTreeMap<String, String>,
    r: &'a str,
    fallback: &'a str,
) -> &'a str {
    if let Some(v) = colors.get(r) {
        return v.as_str();
    }
    if !fallback.is_empty() {
        if let Some(v) = colors.get(fallback) {
            return v.as_str();
        }
        return fallback;
    }
    r
}

fn parse_gradient(colors: &BTreeMap<String, String>, spec: &str) -> (Vec<String>, Option<String>) {
    let mut grad_colors = Vec::new();
    let mut angle = None;
    for part in spec.split_whitespace() {
        if part.is_empty() {
            continue;
        }
        if let Some(num) = part.strip_suffix("deg") {
            let check = num.strip_prefix('-').unwrap_or(num);
            if !check.is_empty()
                && check.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            {
                angle = Some(num.to_string());
                continue;
            }
        }
        let resolved = colors.get(part).map(|s| s.as_str()).unwrap_or(part);
        grad_colors.push(resolved.to_string());
    }
    (grad_colors, angle)
}

fn color_to_shell_hex(colors: &BTreeMap<String, String>, raw: &str) -> String {
    let trimmed = raw.trim();
    let color = colors.get(trimmed).map(|s| s.as_str()).unwrap_or(trimmed);
    if color.starts_with('#')
        && (color.len() == 7 || color.len() == 9)
        && color[1..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        return format!("#{}", &color[1..7]);
    }
    let lower = color.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))
        .and_then(|s| s.strip_suffix(')'))
    {
        if (inner.len() == 6 || inner.len() == 8)
            && inner.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return format!("#{}", &color[color.find('(').unwrap_or(0) + 1..][..6]);
        }
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() == 3 || parts.len() == 4 {
            if let (Ok(r), Ok(g), Ok(b)) = (
                parts[0].trim().parse::<u16>(),
                parts[1].trim().parse::<u16>(),
                parts[2].trim().parse::<u16>(),
            ) {
                return format!("#{:02x}{:02x}{:02x}", r.min(255), g.min(255), b.min(255));
            }
        }
    }
    if lower.starts_with("0x")
        && lower.len() == 10
        && lower[2..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        return format!("#{}", &color[4..10]);
    }
    color.to_string()
}

fn eval_function_token(colors: &BTreeMap<String, String>, content: &str) -> Option<String> {
    let parts: Vec<&str> = content.split_whitespace().collect();
    let fn_name = *parts.first()?;
    match fn_name {
        "mix" | "mix_strip" | "mix_rgb" if parts.len() == 4 => {
            let start = colors.get(parts[1])?;
            let end = colors.get(parts[2])?;
            let mixed = mix_hex(start, end, parts[3])?;
            match fn_name {
                "mix" => Some(mixed),
                "mix_strip" => Some(mixed.trim_start_matches('#').to_string()),
                "mix_rgb" => hex_to_rgb_csv(&mixed),
                _ => None,
            }
        }
        "hypr_gradient" | "gradient_start" | "shell_gradient" if parts.len() >= 2 => {
            let key = parts[1];
            let fallback = parts.get(2).copied().unwrap_or("");
            let spec = resolve_theme_ref(colors, key, fallback);
            let (gcolors, angle) = parse_gradient(colors, spec);
            match fn_name {
                "hypr_gradient" => {
                    if gcolors.is_empty() {
                        Some(format!("\"{spec}\""))
                    } else if gcolors.len() == 1 {
                        Some(format!("\"{}\"", gcolors[0]))
                    } else {
                        let joined = gcolors
                            .iter()
                            .map(|c| format!("\"{c}\""))
                            .collect::<Vec<_>>()
                            .join(", ");
                        if let Some(ang) = angle {
                            Some(format!("{{ colors = {{ {joined} }}, angle = {ang} }}"))
                        } else {
                            Some(format!("{{ colors = {{ {joined} }} }}"))
                        }
                    }
                }
                "gradient_start" => {
                    if gcolors.is_empty() {
                        Some(color_to_shell_hex(colors, spec))
                    } else {
                        Some(color_to_shell_hex(colors, &gcolors[0]))
                    }
                }
                "shell_gradient" => {
                    if gcolors.is_empty() {
                        Some(spec.to_string())
                    } else {
                        let mut v = gcolors.join(" ");
                        if let Some(ang) = angle {
                            v.push_str(&format!(" {ang}deg"));
                        }
                        Some(v)
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn render_template_text(
    tpl: &str,
    simple_values: &HashMap<String, String>,
    colors: &BTreeMap<String, String>,
) -> String {
    let mut out = String::with_capacity(tpl.len());
    let mut rest = tpl;
    while let Some(open) = rest.find("{{") {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 2..];
        let Some(close) = after_open.find("}}") else {
            out.push_str(&rest[open..]);
            return out;
        };
        let token_full = &rest[open..open + 2 + close + 2];
        let inner = after_open[..close].trim();

        if let Some(val) = simple_values.get(token_full) {
            out.push_str(val);
            rest = &after_open[close + 2..];
        } else if let Some(val) = eval_function_token(colors, inner) {
            out.push_str(&val);
            rest = &after_open[close + 2..];
        } else {
            // Unrecognized {{ ... }} token: advance by 1 byte just like awk renderer.
            out.push('{');
            rest = &rest[open + 1..];
        }
    }
    out.push_str(rest);
    out
}

fn is_section_header(line: &str) -> Option<&str> {
    let t = line.trim();
    if !t.starts_with('[') {
        return None;
    }
    let end = t.find(']')?;
    let after = t[end + 1..].trim();
    if !after.is_empty() && !after.starts_with('#') {
        return None;
    }
    Some(t[1..end].trim())
}

fn apply_shell_section_overrides(next_theme_dir: &Path) -> Result<()> {
    let shell_toml = next_theme_dir.join("shell.toml");
    if !shell_toml.is_file() {
        return Ok(());
    }
    let mut overrides: Vec<PathBuf> = fs::read_dir(next_theme_dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            name.starts_with("shell.") && name.ends_with(".toml") && name != "shell.toml" && p.is_file()
        })
        .collect();
    overrides.sort();
    if overrides.is_empty() {
        return Ok(());
    }

    let mut shell_text = fs::read_to_string(&shell_toml)?;
    for ov in overrides {
        let name = ov.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let section = name
            .strip_prefix("shell.")
            .and_then(|s| s.strip_suffix(".toml"))
            .unwrap_or("");
        if section.is_empty()
            || !section
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            continue;
        }
        let ov_raw = fs::read_to_string(&ov)?;
        let mut body_lines = Vec::new();
        for line in ov_raw.lines() {
            if is_section_header(line) == Some(section) {
                continue;
            }
            body_lines.push(line);
        }
        let body = body_lines.join("\n");

        let mut out_lines: Vec<String> = Vec::new();
        let mut in_section = false;
        let mut emitted = false;
        let mut had_lines = false;
        for line in shell_text.lines() {
            had_lines = true;
            if let Some(sec) = is_section_header(line) {
                if in_section {
                    if !emitted {
                        out_lines.push(format!("[{section}]"));
                        if !body.is_empty() {
                            out_lines.push(body.clone());
                        }
                        emitted = true;
                    }
                    in_section = false;
                }
                if sec == section {
                    in_section = true;
                    continue;
                }
            }
            if !in_section {
                out_lines.push(line.to_string());
            }
        }
        if in_section || !emitted {
            if had_lines {
                out_lines.push(String::new());
            }
            out_lines.push(format!("[{section}]"));
            if !body.is_empty() {
                out_lines.push(body);
            }
        }
        shell_text = out_lines.join("\n") + "\n";
    }
    atomic_write_str(&shell_toml, &shell_text)?;
    Ok(())
}

pub fn render_theme_templates(next_theme_dir: &Path) -> Result<()> {
    let templates_dir = paths::omarchy_path().join("default/themed");
    let user_templates_dir = paths::omarchy_config_dir().join("themed");
    let colors_file = next_theme_dir.join("colors.toml");

    if colors_file.is_file() {
        let colors = resolve_theme_colors(&colors_file)?;
        let mut simple_values: HashMap<String, String> = HashMap::new();
        for (k, v) in &colors {
            simple_values.insert(format!("{{{{ {k} }}}}"), v.clone());
            simple_values.insert(
                format!("{{{{ {k}_strip }}}}"),
                v.strip_prefix('#').unwrap_or(v).to_string(),
            );
            if parse_hex_rgb(v).is_some() {
                if let Some(rgb) = hex_to_rgb_csv(v) {
                    simple_values.insert(format!("{{{{ {k}_rgb }}}}"), rgb);
                }
            }
        }

        let mut template_files: Vec<PathBuf> = Vec::new();
        for dir in [&user_templates_dir, &templates_dir] {
            if let Ok(entries) = fs::read_dir(dir) {
                let mut files: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("tpl") && p.is_file())
                    .collect();
                files.sort();
                template_files.extend(files);
            }
        }

        let mut rendered: HashSet<String> = HashSet::new();
        for tpl_path in template_files {
            let Some(fname) = tpl_path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let Some(out_name) = fname.strip_suffix(".tpl") else {
                continue;
            };
            let out_path = next_theme_dir.join(out_name);
            if out_path.is_file() || !rendered.insert(out_name.to_string()) {
                continue;
            }
            let raw = fs::read_to_string(&tpl_path)?;
            let out_text = render_template_text(&raw, &simple_values, &colors);
            fs::write(&out_path, out_text)?;
        }
    }

    apply_shell_section_overrides(next_theme_dir)?;

    let glassy_flag = paths::omarchy_state_dir().join("toggles/hypr/window-glassy.lua");
    if glassy_flag.is_file() {
        let _ = Command::new("omarchy-theme-set-glass")
            .arg(next_theme_dir)
            .status();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_substitution_matches_awk() {
        let mut colors = BTreeMap::new();
        colors.insert("background".into(), "#1e1e2e".into());
        colors.insert("accent".into(), "#89b4fa".into());
        let mut simple = HashMap::new();
        simple.insert("{{ background }}".into(), "#1e1e2e".into());
        simple.insert("{{ background_strip }}".into(), "1e1e2e".into());
        simple.insert("{{ background_rgb }}".into(), "30,30,46".into());

        let tpl = "bg={{ background }} rgb={{ background_rgb }} mix={{ mix background accent 20% }}";
        let rendered = render_template_text(tpl, &simple, &colors);
        assert_eq!(rendered, "bg=#1e1e2e rgb=30,30,46 mix=#333c57");
    }
}
