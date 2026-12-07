use omarchy_core::paths;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

const RED: &str = "\x1b[91m";
const GREEN: &str = "\x1b[92m";
const YELLOW: &str = "\x1b[93m";
const CYAN: &str = "\x1b[96m";
const BOLD: &str = "\x1b[1m";
const RESET: &str = "\x1b[0m";

pub fn glob_match_ci(pattern: &str, text: &str) -> bool {
    let p = pattern.to_ascii_lowercase();
    let t = text.to_ascii_lowercase();
    let (pb, tb) = (p.as_bytes(), t.as_bytes());
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_pi, mut star_ti) = (None::<usize>, 0usize);
    while ti < tb.len() {
        if pi < pb.len() && (pb[pi] == b'?' || pb[pi] == tb[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < pb.len() && pb[pi] == b'*' {
            star_pi = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < pb.len() && pb[pi] == b'*' {
        pi += 1;
    }
    pi == pb.len()
}

fn expand_home(home: &Path, raw: &str) -> PathBuf {
    if raw == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return home.join(rest);
    }
    PathBuf::from(raw.replace('~', &home.to_string_lossy()))
}

fn scan_broken_symlinks(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if let Ok(md) = fs::symlink_metadata(&p) {
            if md.file_type().is_symlink() {
                if !p.exists() {
                    let target = fs::read_link(&p)
                        .map(|t| t.to_string_lossy().into_owned())
                        .unwrap_or_else(|_| "?".into());
                    out.push((p, target));
                }
            } else if md.is_dir() {
                scan_broken_symlinks(&p, out);
            }
        }
    }
}

pub fn run(args: &[String]) -> i32 {
    let verbose = args.iter().any(|a| a == "--verbose" || a == "-v");
    let as_json = args.iter().any(|a| a == "--json");

    let home = paths::home_dir();
    let config_file = home.join(".config/omarchy/cloud-sync.json");
    let manifest_json = home.join(".config/omarchy/manifests/DAEMONOS_BACKUP_MANIFEST.json");
    let manifest_md = home.join(".config/omarchy/manifests/DAEMONOS_BACKUP_MANIFEST.md");

    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut passes: Vec<String> = Vec::new();

    println!("{BOLD}=== DaemonOS Backup Integrity & Drift Validator ==={RESET}\n");
    println!("{BOLD}[1/7] Verifying Configuration & Manifest Files...{RESET}");
    for (p, desc) in [
        (&config_file, "cloud-sync.json"),
        (&manifest_json, "DAEMONOS_BACKUP_MANIFEST.json"),
        (&manifest_md, "DAEMONOS_BACKUP_MANIFEST.md"),
    ] {
        if p.exists() {
            passes.push(format!("{desc} exists: {}", p.display()));
            println!("  {GREEN}✔{RESET} {desc} found ({})", p.display());
        } else {
            errors.push(format!("Missing required file: {}", p.display()));
            println!("  {RED}✖{RESET} Missing {desc} at {}", p.display());
        }
    }

    if !config_file.exists() || !manifest_json.exists() {
        println!("\n{RED}Critical files missing. Aborting audit.{RESET}");
        return 1;
    }

    let cfg: Value = match fs::read_to_string(&config_file).and_then(|s| Ok(serde_json::from_str(&s)?)) {
        Ok(v) => {
            println!("  {GREEN}✔{RESET} cloud-sync.json is valid JSON");
            v
        }
        Err(e) => {
            println!("  {RED}✖{RESET} cloud-sync.json JSON parse error: {e}");
            return 1;
        }
    };

    let manifest: Value = match fs::read_to_string(&manifest_json).and_then(|s| Ok(serde_json::from_str(&s)?)) {
        Ok(v) => {
            println!("  {GREEN}✔{RESET} DAEMONOS_BACKUP_MANIFEST.json is valid JSON");
            v
        }
        Err(e) => {
            println!("  {RED}✖{RESET} DAEMONOS_BACKUP_MANIFEST.json parse error: {e}");
            return 1;
        }
    };

    println!("\n{BOLD}[2/7] Verifying Configured Backup Source Paths...{RESET}");
    let folders = cfg.get("folders").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    for fld in &folders {
        if !fld.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true) {
            if verbose {
                println!(
                    "  {CYAN}ℹ{RESET} Skipping disabled item: {}",
                    fld.get("name").and_then(|v| v.as_str()).unwrap_or("")
                );
            }
            continue;
        }
        let p_str = fld.get("path").and_then(|v| v.as_str()).unwrap_or("");
        if p_str == "system" {
            continue;
        }
        let src = expand_home(&home, p_str);
        let fld_name = fld.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if !src.exists() {
            warnings.push(format!("Source directory missing for '{fld_name}': {}", src.display()));
            println!("  {YELLOW}⚠{RESET} Source directory not found: {} ({fld_name})", src.display());
        } else {
            let fld_type = fld.get("type").and_then(|v| v.as_str()).unwrap_or("directory");
            if fld_type == "selective" {
                if let Some(subs) = fld.get("subdirs").and_then(|v| v.as_array()) {
                    for sub in subs.iter().filter_map(|v| v.as_str()) {
                        let sp = src.join(sub);
                        if !sp.exists() {
                            warnings.push(format!("Selective sub-path not found: {} in {fld_name}", sp.display()));
                            if verbose {
                                println!("  {YELLOW}⚠{RESET} Selective sub-item missing: {}", sp.display());
                            }
                        } else {
                            passes.push(format!("Selective item verified: {}", sp.display()));
                        }
                    }
                }
            } else if fld_type == "files"
                && let Some(files) = fld.get("files").and_then(|v| v.as_array())
            {
                for fn_name in files.iter().filter_map(|v| v.as_str()) {
                    let fp = src.join(fn_name);
                    if !fp.exists() {
                        warnings.push(format!("File not found: {} in {fld_name}", fp.display()));
                        println!("  {YELLOW}⚠{RESET} File missing: {}", fp.display());
                    } else {
                        passes.push(format!("File verified: {}", fp.display()));
                    }
                }
            }
            passes.push(format!("Source verified: {}", src.display()));
        }
    }

    println!("\n{BOLD}[3/7] Verifying DaemonOS Session Switching Logic...{RESET}");
    let session_files = [
        ("/usr/share/wayland-sessions/daemon-os.desktop".into(), "Wayland Session Desktop File"),
        ("/usr/share/wayland-sessions/hyprland-experimental.desktop".into(), "Wayland Session Alias Symlink"),
        (home.join(".local/bin/daemon-os-session"), "DaemonOS Session Script"),
        (home.join(".local/bin/start-daemon-os-hyprland"), "DaemonOS Hyprland Bootstrap"),
        (home.join(".local/bin/daemon-os-autostart"), "DaemonOS Autostart Engine"),
        (home.join(".local/bin/daemon-os-logout"), "DaemonOS Logout Script"),
        (home.join(".local/bin/switch-profile"), "Profile Switcher CLI"),
        (home.join(".config/hypr/daemon-os/hyprland.lua"), "DaemonOS Hyprland Config"),
    ];
    for (sf, desc) in session_files {
        if sf.exists() || fs::symlink_metadata(&sf).is_ok() {
            println!("  {GREEN}✔{RESET} {desc} present ({})", sf.display());
            passes.push(format!("Session component: {desc}"));
        } else {
            errors.push(format!("Missing core session component: {} ({desc})", sf.display()));
            println!("  {RED}✖{RESET} {desc} MISSING ({})", sf.display());
        }
    }

    println!("\n{BOLD}[4/7] Auditing AI Agent Policy Rules...{RESET}");
    let agent_rules = [
        (home.join(".agents/rules/daemonos-backup-policy.md"), "Universal Agent Policy Rule"),
        (home.join("AGENTS.md"), "Home Root AGENTS.md"),
        (home.join("Work/AGENTS.md"), "Work Workspace AGENTS.md"),
        (home.join(".claude/CLAUDE.md"), "Claude Code Global Instructions"),
        (home.join(".codex/instructions.md"), "Codex / ChatGPT Global Instructions"),
        (home.join(".copilot/instructions.md"), "GitHub Copilot Global Instructions"),
        (home.join(".pi/agent/INSTRUCTIONS.md"), "Pi Agent Global Instructions"),
        (home.join(".zcode/instructions.md"), "ZCode Global Instructions"),
    ];
    for (rf, desc) in agent_rules {
        if rf.exists() {
            println!("  {GREEN}✔{RESET} {desc} present ({})", rf.display());
            passes.push(format!("Agent rule: {desc}"));
        } else {
            warnings.push(format!("Missing agent instruction file: {} ({desc})", rf.display()));
            println!("  {YELLOW}⚠{RESET} {desc} missing ({})", rf.display());
        }
    }

    println!("\n{BOLD}[5/7] Checking for Broken Symbolic Links...{RESET}");
    let mut broken = Vec::new();
    for sdir in [
        home.join(".config/hypr"),
        home.join(".config/caelestia"),
        home.join(".agents"),
        home.join(".local/bin"),
    ] {
        if sdir.exists() {
            scan_broken_symlinks(&sdir, &mut broken);
        }
    }
    if broken.is_empty() {
        println!("  {GREEN}✔{RESET} No broken symbolic links found in primary desktop directories");
    } else {
        for (b, tgt) in broken {
            warnings.push(format!("Broken symlink detected: {}", b.display()));
            println!("  {YELLOW}⚠{RESET} Broken symlink: {} -> {tgt}", b.display());
        }
    }

    println!("\n{BOLD}[6/7] Auditing Secrets Exclusion Rules...{RESET}");
    let exclude_pats: Vec<String> = cfg
        .get("exclude_patterns")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(ToString::to_string)).collect())
        .unwrap_or_default();
    let required_pats = [
        "*client_secret*.json",
        "*oauth_creds*.json",
        "*auth.json",
        "*_cookies.txt",
        "*.key",
        ".env",
    ];
    let mut missing_filters = false;
    for rp in required_pats {
        if exclude_pats.iter().any(|ep| glob_match_ci(ep, rp) || rp.contains(ep.as_str())) {
            passes.push(format!("Secret exclusion active: {rp}"));
        } else {
            missing_filters = true;
            errors.push(format!("Exclude pattern missing for secret pattern: {rp}"));
            println!("  {RED}✖{RESET} Missing exclude pattern for: {rp}");
        }
    }
    if !missing_filters {
        println!(
            "  {GREEN}✔{RESET} All {} critical secret exclusion filters verified active in cloud-sync.json",
            required_pats.len()
        );
    }

    println!("\n{BOLD}[7/7] Verifying Manifest & System Parity...{RESET}");
    let mut manifest_items: HashMap<String, &Value> = HashMap::new();
    if let Some(arr) = manifest.get("items").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                manifest_items.insert(id.to_string(), item);
            }
        }
    }
    for fld in &folders {
        let Some(fid) = fld.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        if !manifest_items.contains_key(fid) {
            warnings.push(format!("Folder '{fid}' in cloud-sync.json is not listed in DAEMONOS_BACKUP_MANIFEST.json"));
            println!("  {YELLOW}⚠{RESET} Unmanifested backup item: {fid}");
        } else {
            passes.push(format!("Manifest entry matched: {fid}"));
        }
    }

    for primary in [&manifest_json, &manifest_md] {
        let Some(name) = primary.file_name() else {
            continue;
        };
        let mirror = home.join("Work").join(name);
        let eq = fs::read(primary).ok() == fs::read(&mirror).ok();
        if !mirror.is_file() || !eq {
            errors.push(format!("Backup manifest mirror differs: {}", name.to_string_lossy()));
        }
    }

    let home_str = home.to_string_lossy().into_owned();
    for fld in &folders {
        let Some(fid) = fld.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(item) = manifest_items.get(fid) else {
            continue;
        };
        for (ck, mk) in [("path", "source"), ("remote_subpath", "destination")] {
            let actual = fld.get(ck).and_then(|v| v.as_str()).unwrap_or("").replace(&home_str, "~");
            let expected = item.get(mk).and_then(|v| v.as_str()).unwrap_or("").replace(&home_str, "~");
            if actual != expected {
                errors.push(format!("Backup mapping drift for {fid}: {ck}"));
            }
        }
        for key in ["files", "subdirs"] {
            let a = fld.get(key).and_then(|v| v.as_array());
            let b = item.get(key).and_then(|v| v.as_array());
            let same = match (a, b) {
                (None, None) => true,
                (Some(x), Some(y)) => x == y,
                (Some(x), None) => x.is_empty(),
                (None, Some(y)) => y.is_empty(),
            };
            if !same {
                errors.push(format!("Backup leaf drift for {fid}: {key}"));
            }
        }
    }

    for e in &errors {
        println!("  {RED}✖{RESET} {e}");
    }
    println!("\n{BOLD}=== Audit Summary ==={RESET}");
    println!("  {GREEN}Passed checks:{RESET} {}", passes.len());
    println!("  {YELLOW}Warnings:{RESET}      {}", warnings.len());
    println!("  {RED}Errors:{RESET}        {}", errors.len());

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "passed": errors.is_empty(),
                "passes_count": passes.len(),
                "warnings": warnings,
                "errors": errors,
            }))
            .unwrap_or_default()
        );
    }

    if !errors.is_empty() {
        println!(
            "\n{RED}{BOLD}Audit failed with {} error(s). Please review the log above.{RESET}",
            errors.len()
        );
        1
    } else if !warnings.is_empty() {
        println!(
            "\n{YELLOW}{BOLD}Audit completed with {} non-critical warning(s). Review the warnings; full coverage is not confirmed.{RESET}",
            warnings.len()
        );
        0
    } else {
        println!(
            "\n{GREEN}{BOLD}Audit completed successfully with zero drift! Configured paths and manifest mappings match.{RESET}"
        );
        0
    }
}
