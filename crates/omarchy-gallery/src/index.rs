use anyhow::Result;
use omarchy_core::io::{stat_sig, StatSig};
use omarchy_core::paths;
use rkyv::util::AlignedVec;
use rkyv::{Archive, Deserialize as RkyvDeserialize, Serialize as RkyvSerialize};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Archive, RkyvDeserialize, RkyvSerialize, Debug, Clone, Default)]
pub struct WallpaperMeta {
    pub title: String,
    pub accent: String,
    pub background: String,
    pub foreground: String,
}

#[derive(Archive, RkyvDeserialize, RkyvSerialize, Debug, Clone, Default)]
pub struct GalleryIndex {
    pub names_mtime_ns: i128,
    pub names_size: u64,
    pub groups_mtime_ns: i128,
    pub groups_size: u64,
    pub library_mtime_ns: i128,
    pub library_size: u64,
    pub names: HashMap<String, String>,
    pub assignments: HashMap<String, String>,
    pub first: HashMap<String, String>,
    pub allowlist: Option<Vec<String>>,
    pub wallpapers: HashMap<String, WallpaperMeta>,
}

#[derive(Deserialize)]
struct RawGroups {
    #[serde(default)]
    assignments: HashMap<String, String>,
    #[serde(default)]
    first: HashMap<String, String>,
}

#[derive(Deserialize)]
struct RawWallpaperEntry {
    #[serde(default)]
    title: String,
    #[serde(default)]
    accent: String,
    #[serde(default)]
    background: String,
    #[serde(default)]
    foreground: String,
}

#[derive(Deserialize)]
struct RawLibrary {
    #[serde(default)]
    wallpapers: HashMap<String, RawWallpaperEntry>,
    #[serde(default)]
    omarchy_stock_theme_allowlist: Option<Vec<String>>,
}

fn sig_pair(sig: Option<StatSig>) -> (i128, u64) {
    sig.map(|s| (s.mtime_ns, s.size)).unwrap_or((-1, 0))
}

fn read_aligned_file(path: &Path) -> Option<AlignedVec<16>> {
    let mut f = File::open(path).ok()?;
    let cap = f.metadata().ok().map(|m| m.len() as usize).unwrap_or(0);
    let mut buf = AlignedVec::<16>::with_capacity(cap);
    let mut tmp = Vec::with_capacity(cap);
    f.read_to_end(&mut tmp).ok()?;
    buf.extend_from_slice(&tmp);
    Some(buf)
}

pub struct GalleryIndexCache {
    bytes: AlignedVec<16>,
}

impl GalleryIndexCache {
    /// Load validated zero-copy index bytes without allocating per-theme HashMaps.
    pub fn load() -> Result<Self> {
        let config = paths::omarchy_config_dir();
        let names_path = config.join("theme-names.json");
        let groups_path = config.join("theme-groups.json");
        let lib_path = config.join("wallpaper-library.json");

        let names_sig = sig_pair(stat_sig(&names_path));
        let groups_sig = sig_pair(stat_sig(&groups_path));
        let lib_sig = sig_pair(stat_sig(&lib_path));

        let cache_dir = paths::omarchy_cache_dir().join("theme-selector-v5");
        let rkyv_path = cache_dir.join("index.rkyv");

        if let Some(bytes) = read_aligned_file(&rkyv_path) {
            if let Ok(archived) = rkyv::access::<ArchivedGalleryIndex, rkyv::rancor::Error>(&bytes)
            {
                if archived.names_mtime_ns == names_sig.0
                    && archived.names_size == names_sig.1
                    && archived.groups_mtime_ns == groups_sig.0
                    && archived.groups_size == groups_sig.1
                    && archived.library_mtime_ns == lib_sig.0
                    && archived.library_size == lib_sig.1
                {
                    return Ok(Self { bytes });
                }
            }
        }

        let index = build_index_from_json(&names_path, &groups_path, &lib_path, names_sig, groups_sig, lib_sig);
        let encoded = rkyv::to_bytes::<rkyv::rancor::Error>(&index)?;
        let _ = omarchy_core::io::atomic_write_bytes(&rkyv_path, &encoded, None);
        Ok(Self { bytes: encoded })
    }

    #[inline]
    pub fn archived(&self) -> &ArchivedGalleryIndex {
        // Safety: `bytes` was verified by `rkyv::access` or produced by `rkyv::to_bytes` in `load()`.
        unsafe { rkyv::access_unchecked::<ArchivedGalleryIndex>(&self.bytes) }
    }

    pub fn display_name(&self, slug: &str) -> String {
        if let Some(v) = self.archived().names.get(slug) {
            return v.as_str().to_string();
        }
        title_case_slug(slug)
    }

    pub fn title_for_slug(&self, slug: &str) -> String {
        let a = self.archived();
        if let Some(v) = a.names.get(slug) {
            return v.as_str().to_string();
        }
        if let Some(meta) = a.wallpapers.get(slug) {
            if !meta.title.is_empty() {
                return meta.title.as_str().to_string();
            }
        }
        title_case_slug(slug)
    }

    pub fn group_for(&self, slug: &str) -> &str {
        self.archived()
            .assignments
            .get(slug)
            .map(|s| s.as_str())
            .unwrap_or("")
    }

    pub fn first_for_group(&self, group: &str) -> Option<&str> {
        self.archived().first.get(group).map(|s| s.as_str())
    }

    pub fn palette_for(&self, slug: &str) -> String {
        self.archived()
            .wallpapers
            .get(slug)
            .filter(|m| !m.accent.is_empty())
            .map(|m| {
                format!(
                    "{},{},{}",
                    m.accent.as_str(),
                    m.background.as_str(),
                    m.foreground.as_str()
                )
            })
            .unwrap_or_default()
    }

    #[allow(dead_code)]
    pub fn is_allowed(&self, slug: &str) -> bool {
        match &self.archived().allowlist {
            rkyv::option::ArchivedOption::Some(list) => list.iter().any(|s| s.as_str() == slug),
            rkyv::option::ArchivedOption::None => true,
        }
    }

    #[allow(dead_code)]
    pub fn has_allowlist(&self) -> bool {
        matches!(
            self.archived().allowlist,
            rkyv::option::ArchivedOption::Some(_)
        )
    }

    pub fn group_slugs(&self, group: &str) -> Vec<String> {
        let a = self.archived();
        let mut out = Vec::new();
        for (k, v) in a.assignments.iter() {
            if v.as_str() == group {
                out.push(k.as_str().to_string());
            }
        }
        out
    }

    pub fn all_groups_map(&self) -> BTreeMap<String, Vec<String>> {
        let a = self.archived();
        let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (slug, grp) in a.assignments.iter() {
            let g = grp.as_str();
            if !g.is_empty() {
                grouped
                    .entry(g.to_string())
                    .or_default()
                    .push(slug.as_str().to_string());
            }
        }
        grouped
    }

    pub fn contains_assignment(&self, slug: &str) -> bool {
        self.archived().assignments.get(slug).is_some()
    }

    pub fn hidden_defaults(&self, stock_dir: &Path) -> HashSet<String> {
        let rkyv::option::ArchivedOption::Some(allowed) = &self.archived().allowlist else {
            return HashSet::new();
        };
        let allowed_set: HashSet<&str> = allowed.iter().map(|s| s.as_str()).collect();
        let mut defaults = HashSet::new();
        for root in [stock_dir, Path::new("/usr/share/omarchy/themes")] {
            if let Ok(entries) = fs::read_dir(root) {
                for entry in entries.flatten() {
                    if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                        if let Some(name) = entry.file_name().to_str() {
                            if !allowed_set.contains(name) {
                                defaults.insert(name.to_string());
                            }
                        }
                    }
                }
            }
        }
        defaults
    }

    pub fn resolve_name(&self, value: &str) -> Result<String> {
        let a = self.archived();
        if a.names.get(value).is_some() {
            return Ok(value.to_string());
        }
        let target = normalize_name(value);
        let mut matches = Vec::new();
        for (slug, title) in a.names.iter() {
            if normalize_name(title.as_str()) == target {
                matches.push(slug.as_str());
            }
        }
        if matches.len() > 1 {
            anyhow::bail!("Ambiguous theme name: {value}");
        }
        Ok(matches
            .first()
            .map(|s| (*s).to_string())
            .unwrap_or_else(|| value.to_string()))
    }
}

fn build_index_from_json(
    names_path: &Path,
    groups_path: &Path,
    lib_path: &Path,
    names_sig: (i128, u64),
    groups_sig: (i128, u64),
    lib_sig: (i128, u64),
) -> GalleryIndex {
    let names: HashMap<String, String> = fs::read_to_string(names_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let raw_groups: RawGroups = fs::read_to_string(groups_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(RawGroups {
            assignments: HashMap::new(),
            first: HashMap::new(),
        });

    let raw_lib: RawLibrary = fs::read_to_string(lib_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(RawLibrary {
            wallpapers: HashMap::new(),
            omarchy_stock_theme_allowlist: None,
        });

    let wallpapers = raw_lib
        .wallpapers
        .into_iter()
        .map(|(k, v)| {
            (
                k,
                WallpaperMeta {
                    title: v.title,
                    accent: v.accent,
                    background: v.background,
                    foreground: v.foreground,
                },
            )
        })
        .collect();

    GalleryIndex {
        names_mtime_ns: names_sig.0,
        names_size: names_sig.1,
        groups_mtime_ns: groups_sig.0,
        groups_size: groups_sig.1,
        library_mtime_ns: lib_sig.0,
        library_size: lib_sig.1,
        names,
        assignments: raw_groups.assignments,
        first: raw_groups.first,
        allowlist: raw_lib.omarchy_stock_theme_allowlist,
        wallpapers,
    }
}

impl GalleryIndex {
    pub fn load_cached() -> Result<Self> {
        let config = paths::omarchy_config_dir();
        let names_path = config.join("theme-names.json");
        let groups_path = config.join("theme-groups.json");
        let lib_path = config.join("wallpaper-library.json");

        let names_sig = sig_pair(stat_sig(&names_path));
        let groups_sig = sig_pair(stat_sig(&groups_path));
        let lib_sig = sig_pair(stat_sig(&lib_path));

        let cache_dir = paths::omarchy_cache_dir().join("theme-selector-v5");
        let rkyv_path = cache_dir.join("index.rkyv");

        if let Some(bytes) = read_aligned_file(&rkyv_path) {
            if let Ok(archived) = rkyv::access::<ArchivedGalleryIndex, rkyv::rancor::Error>(&bytes)
            {
                if archived.names_mtime_ns == names_sig.0
                    && archived.names_size == names_sig.1
                    && archived.groups_mtime_ns == groups_sig.0
                    && archived.groups_size == groups_sig.1
                    && archived.library_mtime_ns == lib_sig.0
                    && archived.library_size == lib_sig.1
                {
                    if let Ok(idx) = rkyv::deserialize::<GalleryIndex, rkyv::rancor::Error>(archived)
                    {
                        return Ok(idx);
                    }
                }
            }
        }

        let index = build_index_from_json(&names_path, &groups_path, &lib_path, names_sig, groups_sig, lib_sig);
        if let Ok(encoded) = rkyv::to_bytes::<rkyv::rancor::Error>(&index) {
            let _ = omarchy_core::io::atomic_write_bytes(&rkyv_path, &encoded, None);
        }

        Ok(index)
    }

    pub fn display_name(&self, slug: &str) -> String {
        if let Some(v) = self.names.get(slug) {
            return v.clone();
        }
        title_case_slug(slug)
    }

    pub fn title_for_slug(&self, slug: &str) -> String {
        if let Some(v) = self.names.get(slug) {
            return v.clone();
        }
        if let Some(meta) = self.wallpapers.get(slug) {
            if !meta.title.is_empty() {
                return meta.title.clone();
            }
        }
        title_case_slug(slug)
    }

    pub fn resolve_name(&self, value: &str) -> Result<String> {
        if self.names.contains_key(value) {
            return Ok(value.to_string());
        }
        let target = normalize_name(value);
        let mut matches = Vec::new();
        for (slug, title) in &self.names {
            if normalize_name(title) == target {
                matches.push(slug.as_str());
            }
        }
        if matches.len() > 1 {
            anyhow::bail!("Ambiguous theme name: {value}");
        }
        Ok(matches
            .first()
            .map(|s| (*s).to_string())
            .unwrap_or_else(|| value.to_string()))
    }

    pub fn group_for(&self, slug: &str) -> &str {
        self.assignments
            .get(slug)
            .map(|s| s.as_str())
            .unwrap_or("")
    }

    pub fn hidden_defaults(&self, stock_dir: &Path) -> HashSet<String> {
        let Some(allowed) = &self.allowlist else {
            return HashSet::new();
        };
        let allowed_set: HashSet<&str> = allowed.iter().map(|s| s.as_str()).collect();
        let mut defaults = HashSet::new();
        for root in [stock_dir, Path::new("/usr/share/omarchy/themes")] {
            if let Ok(entries) = fs::read_dir(root) {
                for entry in entries.flatten() {
                    if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                        if let Some(name) = entry.file_name().to_str() {
                            if !allowed_set.contains(name) {
                                defaults.insert(name.to_string());
                            }
                        }
                    }
                }
            }
        }
        defaults
    }

    pub fn members(&self, slugs: impl IntoIterator<Item = String>) -> BTreeMap<String, Vec<String>> {
        let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for slug in slugs {
            let group = self.group_for(&slug).to_string();
            grouped.entry(group).or_default().push(slug);
        }
        for (group, list) in &mut grouped {
            let first = self.first.get(group).map(|s| s.as_str());
            list.sort_by(|a, b| {
                let a_is_first = first == Some(a.as_str());
                let b_is_first = first == Some(b.as_str());
                b_is_first
                    .cmp(&a_is_first)
                    .then_with(|| {
                        self.title_for_slug(a)
                            .to_lowercase()
                            .cmp(&self.title_for_slug(b).to_lowercase())
                    })
                    .then_with(|| a.cmp(b))
            });
        }
        grouped
    }
}

pub fn title_case_slug(slug: &str) -> String {
    slug.replace('-', " ")
        .split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => {
                    let mut out = first.to_uppercase().to_string();
                    out.push_str(&chars.as_str().to_lowercase());
                    out
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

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

pub const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "bmp"];

pub fn is_image_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| IMAGE_EXTS.contains(&ext.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn find_wallpaper(folder: &Path) -> Option<PathBuf> {
    let bg = folder.join("backgrounds");
    if bg.is_dir() {
        if let Ok(entries) = fs::read_dir(&bg) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_file() && is_image_ext(&p) {
                    return Some(p);
                }
            }
        }
    }
    for ext in IMAGE_EXTS {
        let p = folder.join(format!("preview.{ext}"));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn find_preview(folder: &Path) -> Option<PathBuf> {
    for ext in IMAGE_EXTS {
        let p = folder.join(format!("preview.{ext}"));
        if p.is_file() {
            return Some(p);
        }
    }
    find_wallpaper(folder)
}
