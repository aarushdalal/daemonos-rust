use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub const MAX_FILE_SIZE: u64 = 10 * 1024 * 1024;

pub const SECURITY_DENYLIST: &[&str] = &[
    "*id_rsa*",
    "*id_ed25519*",
    "*id_ecdsa*",
    "*id_dsa*",
    "*.pem",
    "*.key",
    "*.keystore",
    "*.p12",
    "*.pfx",
    "*known_hosts*",
    "*authorized_keys*",
    "*.env",
    "*.env.*",
    "*.envrc",
    "*secret*",
    "*credential*",
    "*token*",
    "*password*",
    "*shadow*",
    "*oauth_creds*",
    "*google_accounts*",
    "rclone.conf",
    "*rclone*.conf",
    "*cookies*",
    "*Login Data*",
    "*Web Data*",
    "*.sqlite",
    "*.sqlite-wal",
    "*places.sqlite*",
    "*key4.db*",
    "*cert9.db*",
    "*sessionstore*",
    "*gnome-keyring*",
    "*kwallet*",
    "*.kdbx",
    "*keepass*",
    "*private-keys-v1.d*",
    "*secring*",
    "*/.git/*",
    "*/.git",
    "*.tmp",
    "*.swp",
    "*.swo",
    "*~",
    "*.bak.*",
    "*.log",
    "*.sock",
    "*.pid",
    "__pycache__/*",
    "*.pyc",
    "*.so",
    "*.so.*",
    "*.dll",
    "*.dylib",
    "*.exe",
    "*.bin",
    "*.tar",
    "*.tar.*",
    "*.zip",
    "*.gz",
    "*.xz",
    "*.zst",
    "*/omarchy-timemachine/*",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiscoveredFile {
    pub category: String,
    pub rel_path: String,
    pub abs_path: String,
    pub size: u64,
    pub mtime: i64,
    pub mode: String,
}

struct CategoryDef {
    name: &'static str,
    roots: Vec<PathBuf>,
    include_patterns: &'static [&'static str],
    exclude_patterns: &'static [&'static str],
}

fn categories(home: &Path) -> Vec<CategoryDef> {
    vec![
        CategoryDef {
            name: "Hyprland",
            roots: vec![home.join(".config/hypr")],
            include_patterns: &["*.lua", "*.conf", "animations/*.lua", ".luarc.json"],
            exclude_patterns: &["backup_*/*", "*.bak*"],
        },
        CategoryDef {
            name: "Omarchy",
            roots: vec![home.join(".config/omarchy")],
            include_patterns: &[
                "shell.json",
                "shell.toml",
                "cloud-sync.json",
                "study-mode.json",
                "study-stats.json",
                "fan-curve.json",
                "installed-apps.json",
                "extensions/*.jsonc",
                "hooks/*",
                "hooks/*/*",
                "themed/*",
            ],
            exclude_patterns: &[
                "*.backup*",
                "*.bak*",
                "extracted_wallpapers/*",
                "backgrounds/*",
                "themes/*",
                "plugins/*",
            ],
        },
        CategoryDef {
            name: "Plugins",
            roots: vec![home.join(".config/omarchy/plugins")],
            include_patterns: &[
                "*/manifest.json",
                "*/*.qml",
                "*/*/*.qml",
                "*/*/*/*.qml",
                "*/*.js",
                "*/*/*.js",
                "*/*.json",
                "*/*/*.json",
                "*/*.manifest.json",
                "*/*.lua",
                "*/*.toml",
                "*/*.ini",
                "*/*.conf",
                "*/*.sh",
            ],
            exclude_patterns: &[
                "daemon0.config-timemachine/engine/*",
                "*/.git/*",
                "*.bak*",
                "*~",
            ],
        },
        CategoryDef {
            name: "Themes",
            roots: vec![home.join(".config/omarchy/themes")],
            include_patterns: &[
                "*/*.toml",
                "*/*.theme",
                "*/*.lua",
                "*/*.json",
                "*/*.rgb",
                "*/*/*.toml",
                "*/*/*.theme",
                "*/*/*.lua",
                "*/*/*.json",
            ],
            exclude_patterns: &["*/backgrounds/*", "*/preview*.png", "*/unlock.png"],
        },
        CategoryDef {
            name: "Applications",
            roots: vec![home.join(".config")],
            include_patterns: &[
                "foot/foot.ini",
                "ghostty/config",
                "kitty/kitty.conf",
                "alacritty/alacritty.toml",
                "btop/btop.conf",
                "starship.toml",
                "fastfetch/config.jsonc",
                "lazygit/config.yml",
                "gtk-3.0/settings.ini",
                "gtk-4.0/settings.ini",
                "fontconfig/fonts.conf",
                "wireplumber/wireplumber.conf.d/*.conf",
                "easyeffects/output/*.json",
                "easyeffects/db/easyeffectsrc",
                "dunst/dunstrc",
                "mako/config",
            ],
            exclude_patterns: &["*.bak*"],
        },
        CategoryDef {
            name: "Scripts",
            roots: vec![home.join(".local/bin")],
            include_patterns: &[
                "omarchy-*",
                "switch-audio-profile",
                "hypr-*",
                "tensaku-*",
                "mpris-fast",
                "tmux-sessionizer",
            ],
            exclude_patterns: &["*.pyc", "*~", "*.bak*", "omarchy-config-timemachine*"],
        },
        CategoryDef {
            name: "Antigravity",
            roots: vec![
                home.join(".config/Antigravity IDE"),
                home.join(".config/Antigravity"),
                home.join(".antigravity-ide"),
                home.join(".gemini"),
            ],
            include_patterns: &[
                "User/settings.json",
                "User/keybindings.json",
                "User/snippets/*.json",
                "app_storage.json",
                "Preferences",
                "argv.json",
                "settings.json",
                "projects.json",
                "trustedFolders.json",
                "config/*.json",
                "config/skills/*/*.md",
                "config/skills/*/*/*.md",
                "config/plugins/*/plugin.json",
                "config/plugins/*/skills/*/*.md",
                "config/plugins/*/rules/*.md",
                "antigravity-cli/settings.json",
                "antigravity-cli/jetski_state.pbtxt",
                "antigravity/antigravity_state.pbtxt",
                "antigravity/agyhub_summaries_proto.pb",
            ],
            exclude_patterns: &[
                "oauth_creds.json",
                "google_accounts.json",
                "history.jsonl",
                "*.db",
                "*.db-wal",
                "*.log",
                "*/logs/*",
                "*/Cache/*",
                "*/Code Cache/*",
                "*/GPUCache/*",
                "*/Dawn*/*",
                "*/Crashpad/*",
                "*/blob_storage/*",
                "*/Session Storage/*",
                "*/Local Storage/*",
                "*/workspaceStorage/*",
                "*/globalStorage/*",
                "*/conversations/*",
                "*/brain/*",
                "*/crashes/*",
                "*/presence/*",
                "*/cache/*",
                "*/tmp/*",
                "*/history/*",
                "*.sqlite*",
                "Cookies*",
                "DIPS*",
                "SharedStorage*",
                "Trust Tokens*",
            ],
        },
    ]
}

pub fn glob_match(pattern: &str, text: &str) -> bool {
    fn inner(p: &[u8], t: &[u8]) -> bool {
        let mut pi = 0usize;
        let mut ti = 0usize;
        let mut star_pi: Option<usize> = None;
        let mut star_ti = 0usize;

        while ti < t.len() {
            if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
                pi += 1;
                ti += 1;
            } else if pi < p.len() && p[pi] == b'*' {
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
        while pi < p.len() && p[pi] == b'*' {
            pi += 1;
        }
        pi == p.len()
    }
    inner(pattern.as_bytes(), text.as_bytes())
}

pub fn is_denylisted(path: &Path) -> bool {
    let path_str = path.to_string_lossy();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    for &pat in SECURITY_DENYLIST {
        if glob_match(pat, name) || glob_match(pat, &path_str) {
            return true;
        }
        if pat.contains('/') && glob_match(&format!("*{pat}*"), &path_str) {
            return true;
        }
    }
    let lower = name.to_ascii_lowercase();
    ["token", "id_rsa", "id_ed25519", "auth_token"]
        .iter()
        .any(|s| lower.contains(s))
}

pub fn is_valid_file(path: &Path) -> bool {
    let Ok(md) = fs::metadata(path) else {
        return false;
    };
    if !md.is_file() || md.len() > MAX_FILE_SIZE {
        return false;
    }
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if let Ok(n) = f.read(&mut magic)
        && n == 4
        && (magic == *b"\x7fELF" || magic == *b" ELF")
    {
        return false;
    }
    true
}

fn expand_glob_pattern(root: &Path, pattern: &str) -> Vec<PathBuf> {
    let segs: Vec<&str> = pattern.split('/').collect();
    let mut current = vec![root.to_path_buf()];
    for (idx, seg) in segs.iter().enumerate() {
        let is_last = idx + 1 == segs.len();
        let mut next = Vec::new();
        for dir in current {
            if !seg.contains('*') && !seg.contains('?') {
                let cand = dir.join(seg);
                if if is_last { cand.is_file() } else { cand.is_dir() } {
                    next.push(cand);
                }
                continue;
            }
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for e in entries.flatten() {
                let name = e.file_name();
                let name_str = name.to_string_lossy();
                if glob_match(seg, &name_str) {
                    let p = e.path();
                    if if is_last { p.is_file() } else { p.is_dir() } {
                        next.push(p);
                    }
                }
            }
        }
        current = next;
        if current.is_empty() {
            break;
        }
    }
    current
}

fn build_meta(category: &str, home: &Path, path: &Path) -> Option<DiscoveredFile> {
    if !is_valid_file(path) || is_denylisted(path) {
        return None;
    }
    let rel = path.strip_prefix(home).ok()?.to_string_lossy().into_owned();
    let md = fs::metadata(path).ok()?;
    Some(DiscoveredFile {
        category: category.to_string(),
        rel_path: rel,
        abs_path: path.to_string_lossy().into_owned(),
        size: md.len(),
        mtime: md.mtime(),
        mode: format!("0o{:o}", md.mode()),
    })
}

pub fn discover_all_configs(
    home: &Path,
    enabled_categories: Option<&[String]>,
    extra_paths: Option<&[String]>,
) -> BTreeMap<String, DiscoveredFile> {
    let mut out = BTreeMap::new();

    for cat in categories(home) {
        if let Some(enabled) = enabled_categories
            && !enabled.iter().any(|e| e == cat.name)
        {
            continue;
        }
        let mut seen = HashSet::new();
        for root in &cat.roots {
            if !root.exists() {
                continue;
            }
            for &pat in cat.include_patterns {
                for path in expand_glob_pattern(root, pat) {
                    let rel_to_root = path
                        .strip_prefix(root)
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_else(|_| {
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        });
                    let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if cat
                        .exclude_patterns
                        .iter()
                        .any(|&exc| glob_match(exc, &rel_to_root) || glob_match(exc, fname))
                    {
                        continue;
                    }
                    if let Some(meta) = build_meta(cat.name, home, &path)
                        && seen.insert(meta.rel_path.clone())
                    {
                        out.insert(meta.rel_path.clone(), meta);
                    }
                }
            }
        }
    }

    if let Some(extras) = extra_paths {
        for raw in extras {
            let expanded = if let Some(rest) = raw.strip_prefix("~/") {
                home.join(rest)
            } else {
                PathBuf::from(raw)
            };
            if let Ok(resolved) = fs::canonicalize(expanded)
                && let Some(meta) = build_meta("Custom", home, &resolved)
            {
                out.insert(meta.rel_path.clone(), meta);
            }
        }
    }

    out
}
