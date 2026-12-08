use anyhow::Result;
use omarchy_core::io::{atomic_write_bytes, atomic_write_str, pid_is_alive, stat_sig, FileLock, StatSig};
use omarchy_core::ipc::send_notification;
use omarchy_core::paths;
use rayon::prelude::*;
use rkyv::util::AlignedVec;
use rkyv::{Archive, Deserialize as RkyvDeserialize, Serialize as RkyvSerialize};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::fs::{symlink, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use crate::index::{find_preview, find_wallpaper, is_image_ext, GalleryIndexCache};
use crate::menu_images::{run_menu_images, MenuImagesArgs};
use crate::thumbs::{queue_jobs, thumb_cache_dir, thumb_path_for};

const DEFAULT_CACHE_TTL_SECS: u64 = 21600;

#[derive(Archive, RkyvDeserialize, RkyvSerialize, Debug, Clone, PartialEq)]
struct SwitcherStamp {
    sigs: SwitcherSigs,
    entries: Vec<CachedEntry>,
    slug_links: Vec<(String, String)>,
    group_links: Vec<(String, String)>,
    rows_tsv: String,
    thumb_jobs: Vec<(String, String)>,
    total_wallpapers: usize,
    group_count: usize,
    group_wallpapers: usize,
    info_json: String,
}

#[derive(Archive, RkyvDeserialize, RkyvSerialize, Debug, Clone, PartialEq)]
struct SwitcherSigs {
    mode: String,
    group: String,
    names: (i128, u64),
    groups: (i128, u64),
    library: (i128, u64),
    user_themes: (i128, u64),
    stock: (i128, u64),
    thumb_cache: String,
}

#[derive(Archive, RkyvDeserialize, RkyvSerialize, Debug, Clone, PartialEq)]
struct CachedEntry(String, String, String, String, String);

fn sig_tuple(p: &Path) -> (i128, u64) {
    stat_sig(p).map(|s| (s.mtime_ns, s.size)).unwrap_or((-1, 0))
}

fn read_aligned(path: &Path) -> Option<AlignedVec<16>> {
    let mut f = File::open(path).ok()?;
    let cap = f.metadata().ok().map(|m| m.len() as usize).unwrap_or(0);
    let mut tmp = Vec::with_capacity(cap);
    f.read_to_end(&mut tmp).ok()?;
    let mut buf = AlignedVec::<16>::with_capacity(tmp.len());
    buf.extend_from_slice(&tmp);
    Some(buf)
}

fn cache_ttl_secs() -> u64 {
    std::env::var("OMARCHY_GALLERY_CACHE_TTL")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_CACHE_TTL_SECS)
}

fn short_sha256_12(input: &str) -> String {
    let mut h = Sha256::new();
    h.update(input.as_bytes());
    let d = h.finalize();
    format!(
        "{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        d[0], d[1], d[2], d[3], d[4], d[5]
    )
}

fn sanitize_label(label: &str) -> String {
    label
        .replace('/', "∕")
        .replace('\\', "∖")
        .replace('\n', " ")
}

fn build_rows_and_jobs(entries: &[CachedEntry]) -> (String, Vec<(String, String)>) {
    let mut tsv_lines = Vec::with_capacity(entries.len());
    let mut thumb_jobs: Vec<(String, String)> = Vec::new();
    for CachedEntry(link_str, resolved_bg, v5_thumb, fallback_thumb, pal) in entries {
        let thumb = if !v5_thumb.is_empty() && Path::new(v5_thumb).is_file() {
            v5_thumb.as_str()
        } else {
            if !resolved_bg.is_empty() && !v5_thumb.is_empty() {
                thumb_jobs.push((resolved_bg.clone(), v5_thumb.clone()));
            }
            fallback_thumb.as_str()
        };
        tsv_lines.push(format!("{link_str}\t{thumb}\t{pal}"));
    }
    let new_tsv = if tsv_lines.is_empty() {
        String::new()
    } else {
        tsv_lines.join("\n") + "\n"
    };
    (new_tsv, thumb_jobs)
}

fn cache_is_fresh(tsv_file: &Path, ttl_secs: u64) -> bool {
    let Ok(meta) = fs::metadata(tsv_file) else {
        return false;
    };
    let Ok(mtime) = meta.modified() else {
        return false;
    };
    SystemTime::now()
        .duration_since(mtime)
        .is_ok_and(|age| age.as_secs() < ttl_secs)
}

fn find_theme_folder(slug: &str, user_themes: &Path, stock: &Path) -> Option<PathBuf> {
    let u = user_themes.join(slug);
    if u.is_dir() {
        return Some(u);
    }
    let s = stock.join(slug);
    if s.is_dir() {
        return Some(s);
    }
    None
}

fn collect_theme_folders(
    stock: &Path,
    user_themes: &Path,
    hidden: &HashSet<String>,
) -> BTreeMap<String, PathBuf> {
    let mut map = BTreeMap::new();
    for base in [stock, user_themes] {
        if let Ok(entries) = fs::read_dir(base) {
            for entry in entries.flatten() {
                let p = entry.path();
                if entry.file_type().map(|t| t.is_dir()).unwrap_or_else(|_| p.is_dir()) {
                    if let Some(name) = entry.file_name().to_str() {
                        if !hidden.contains(name) {
                            map.insert(name.to_string(), p);
                        }
                    }
                }
            }
        }
    }
    map
}

fn count_visible_theme_dirs(
    stock: &Path,
    user_themes: &Path,
    hidden: &HashSet<String>,
) -> (usize, Vec<String>) {
    let mut seen: HashSet<String> = HashSet::new();
    let mut all_names: Vec<String> = Vec::new();
    for base in [user_themes, stock] {
        if let Ok(entries) = fs::read_dir(base) {
            for entry in entries.flatten() {
                let ft_dir = entry.file_type().map(|t| t.is_dir() || t.is_symlink()).unwrap_or(false);
                if !ft_dir {
                    continue;
                }
                if let Some(name) = entry.file_name().to_str() {
                    if !hidden.contains(name) && seen.insert(name.to_string()) {
                        all_names.push(name.to_string());
                    }
                }
            }
        }
    }
    (all_names.len(), all_names)
}

fn resolve_selected_from_archived(
    archived: &ArchivedSwitcherStamp,
    mode: &str,
    current: &str,
    current_group: &str,
) -> String {
    if mode == "groups" && !current_group.is_empty() {
        for pair in archived.group_links.iter() {
            if pair.0.as_str() == current_group {
                return pair.1.as_str().to_string();
            }
        }
    }
    if !current.is_empty() {
        for pair in archived.slug_links.iter() {
            if pair.0.as_str() == current {
                return pair.1.as_str().to_string();
            }
        }
    }
    String::new()
}

pub fn run_theme_switcher(
    mode: &str,
    group_arg: &str,
    prepare_only: bool,
    preload: bool,
) -> Result<Option<String>> {
    let config = paths::omarchy_config_dir();
    let stock = paths::omarchy_path().join("themes");
    let user_themes = config.join("themes");
    let state_file = paths::omarchy_state_dir().join("current/theme.name");
    let current = fs::read_to_string(&state_file)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    let idx = GalleryIndexCache::load()?;
    let current_group = if !group_arg.is_empty() {
        group_arg.to_string()
    } else {
        idx.group_for(&current).to_string()
    };

    // Share one cache across all active groups for `groups` and `switcher` modes.
    let (cache_subdir, cache_group_sig) = match mode {
        "groups" => ("groups".to_string(), String::new()),
        "switcher" => ("switcher".to_string(), String::new()),
        _ => (
            format!("{mode}-{}", short_sha256_12(&current_group)),
            current_group.clone(),
        ),
    };
    let cache_root = paths::omarchy_cache_dir().join("theme-selector-v5");
    let cache = cache_root.join(&cache_subdir);
    fs::create_dir_all(&cache)?;
    let thumb_cache = thumb_cache_dir();

    let stamp_rkyv = cache.join(".cache-stamp.rkyv");
    let metadata_file = cache.join(".selector-info.json");
    let tsv_file = cache.join(".rows.tsv");
    let thumb_jobs_file = cache.join(".thumb-jobs.json");

    let names_sig = sig_tuple(&config.join("theme-names.json"));
    let groups_sig = sig_tuple(&config.join("theme-groups.json"));
    let lib_sig = sig_tuple(&config.join("wallpaper-library.json"));
    let user_sig = sig_tuple(&user_themes);
    let stock_sig = sig_tuple(&stock);
    let thumb_cache_str = thumb_cache.to_string_lossy().into_owned();

    if let Some(bytes) = read_aligned(&stamp_rkyv) {
        if let Ok(archived) = rkyv::access::<ArchivedSwitcherStamp, rkyv::rancor::Error>(&bytes) {
            let s = &archived.sigs;
            if s.mode.as_str() == mode
                && s.group.as_str() == cache_group_sig
                && s.names.0 == names_sig.0
                && s.names.1 == names_sig.1
                && s.groups.0 == groups_sig.0
                && s.groups.1 == groups_sig.1
                && s.library.0 == lib_sig.0
                && s.library.1 == lib_sig.1
                && s.user_themes.0 == user_sig.0
                && s.user_themes.1 == user_sig.1
                && s.stock.0 == stock_sig.0
                && s.stock.1 == stock_sig.1
                && s.thumb_cache.as_str() == thumb_cache_str
                && metadata_file.is_file()
                && tsv_file.is_file()
            {
                let selected =
                    resolve_selected_from_archived(archived, mode, &current, &current_group);
                let ttl = cache_ttl_secs();
                let mut rows_tsv = archived.rows_tsv.as_str().to_string();
                let mut jobs_pairs: Vec<(String, String)> = archived
                    .thumb_jobs
                    .iter()
                    .map(|p| (p.0.as_str().to_string(), p.1.as_str().to_string()))
                    .collect();

                if !jobs_pairs.is_empty() || !cache_is_fresh(&tsv_file, ttl) {
                    if let Ok(entries) =
                        rkyv::deserialize::<Vec<CachedEntry>, rkyv::rancor::Error>(
                            &archived.entries,
                        )
                    {
                        let (new_tsv, new_jobs) = build_rows_and_jobs(&entries);
                        if new_tsv != rows_tsv {
                            let _ = atomic_write_str(&tsv_file, &new_tsv);
                        }
                        rows_tsv = new_tsv;
                        jobs_pairs = new_jobs;
                        let jobs_json: Vec<[&str; 2]> = jobs_pairs
                            .iter()
                            .map(|(a, b)| [a.as_str(), b.as_str()])
                            .collect();
                        let _ = atomic_write_str(
                            &thumb_jobs_file,
                            &serde_json::to_string(&jobs_json).unwrap_or_else(|_| "[]".into()),
                        );
                    }
                }

                // Keep .selector-info.json group field current when sharing groups/switcher cache.
                if mode != "themes" {
                    let summary = serde_json::json!({
                        "total_wallpapers": archived.total_wallpapers.to_native() as usize,
                        "group_count": archived.group_count.to_native() as usize,
                        "mode": mode,
                        "group": current_group,
                        "group_wallpapers": archived.group_wallpapers.to_native() as usize,
                    });
                    let next_summary = serde_json::to_string(&summary)? + "\n";
                    if fs::read_to_string(&metadata_file).ok().as_deref() != Some(&next_summary) {
                        let _ = atomic_write_str(&metadata_file, &next_summary);
                    }
                }

                if prepare_only {
                    println!("{}", archived.info_json.as_str());
                    return Ok(None);
                }
                if rows_tsv.is_empty() {
                    return Ok(None);
                }

                let chosen = run_menu_images(MenuImagesArgs {
                    selected,
                    show_labels: true,
                    filterable: true,
                    lazy_thumbnails: true,
                    preload,
                    dirs: vec![cache.to_string_lossy().into_owned()],
                    precomputed_rows: Some(rows_tsv),
                    precomputed_jobs: Some(jobs_pairs),
                    ..Default::default()
                })?;
                if let Some(ch) = chosen {
                    for pair in archived.slug_links.iter() {
                        if pair.1.as_str() == ch {
                            return Ok(Some(pair.0.as_str().to_string()));
                        }
                    }
                }
                return Ok(None);
            }
        }
    }

    // Cold cache miss path: touch ONLY the minimum folders required by `mode`.
    let hidden = idx.hidden_defaults(&stock);
    let mut candidate_folders: Vec<(String, PathBuf, String, String)> = Vec::new();
    let mut buckets: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut all_group_names: Vec<String>;
    let resolved_total_count: usize;

    if mode == "themes" {
        let target_group = &current_group;
        let mut slugs: Vec<String> = if !target_group.is_empty() {
            idx.group_slugs(target_group)
                .into_iter()
                .filter(|s| !hidden.contains(s))
                .collect()
        } else if !current.is_empty() && !hidden.contains(&current) && idx.group_for(&current).is_empty() {
            vec![current.clone()]
        } else {
            Vec::new()
        };

        let first_slug = idx.first_for_group(target_group);
        slugs.sort_by(|a, b| {
            let a_first = first_slug == Some(a.as_str());
            let b_first = first_slug == Some(b.as_str());
            b_first
                .cmp(&a_first)
                .then_with(|| {
                    idx.title_for_slug(a)
                        .to_lowercase()
                        .cmp(&idx.title_for_slug(b).to_lowercase())
                })
                .then_with(|| a.cmp(b))
        });

        let mut valid_slugs = Vec::new();
        for s in slugs {
            if let Some(folder) = find_theme_folder(&s, &user_themes, &stock) {
                candidate_folders.push((idx.title_for_slug(&s), folder, s.clone(), target_group.clone()));
                valid_slugs.push(s);
            }
        }
        buckets.insert(target_group.clone(), valid_slugs);
        let all_groups = idx.all_groups_map();
        all_group_names = all_groups.keys().cloned().collect();
        let (total_dirs, _) = count_visible_theme_dirs(&stock, &user_themes, &hidden);
        resolved_total_count = total_dirs;
    } else if mode == "groups" {
        let (total_dirs, all_names) = count_visible_theme_dirs(&stock, &user_themes, &hidden);
        resolved_total_count = total_dirs;
        let existing_set: HashSet<&str> = all_names.iter().map(String::as_str).collect();
        let all_groups = idx.all_groups_map();
        all_group_names = all_groups.keys().cloned().collect();
        all_group_names.sort_by_key(|a| a.to_lowercase());

        for g in &all_group_names {
            let Some(slugs) = all_groups.get(g) else {
                continue;
            };
            let mut present: Vec<String> = slugs
                .iter()
                .filter(|s| existing_set.contains(s.as_str()))
                .cloned()
                .collect();
            if present.is_empty() {
                continue;
            }
            let first_slug = idx.first_for_group(g).filter(|fs| existing_set.contains(*fs));
            let cover = first_slug.map(str::to_string).or_else(|| {
                present.sort();
                present.first().cloned()
            });
            if let Some(cover_slug) = cover {
                if let Some(cf) = find_theme_folder(&cover_slug, &user_themes, &stock) {
                    candidate_folders.push((
                        format!("{g} ({})", present.len()),
                        cf,
                        cover_slug,
                        g.clone(),
                    ));
                    buckets.insert(g.clone(), present);
                }
            }
        }

        let mut ungrouped: Vec<String> = all_names
            .into_iter()
            .filter(|s| !idx.contains_assignment(s) || idx.group_for(s).is_empty())
            .collect();
        ungrouped.sort_by(|a, b| {
            idx.title_for_slug(a)
                .to_lowercase()
                .cmp(&idx.title_for_slug(b).to_lowercase())
                .then_with(|| a.cmp(b))
        });
        for s in ungrouped {
            if let Some(uf) = find_theme_folder(&s, &user_themes, &stock) {
                candidate_folders.push((idx.title_for_slug(&s), uf, s, String::new()));
            }
        }
    } else {
        // switcher (all themes)
        let folder_map = collect_theme_folders(&stock, &user_themes, &hidden);
        resolved_total_count = folder_map.len();
        let mut group_set: HashSet<String> = HashSet::new();
        for s in folder_map.keys() {
            let g = idx.group_for(s);
            if !g.is_empty() {
                group_set.insert(g.to_string());
            }
        }
        all_group_names = group_set.into_iter().collect();
        all_group_names.sort_by_key(|a| a.to_lowercase());

        let mut slugs: Vec<String> = folder_map.keys().cloned().collect();
        for slug in &slugs {
            let g = idx.group_for(slug).to_string();
            buckets.entry(g).or_default().push(slug.clone());
        }
        slugs.sort_by(|a, b| {
            idx.title_for_slug(a)
                .to_lowercase()
                .cmp(&idx.title_for_slug(b).to_lowercase())
                .then_with(|| a.cmp(b))
        });
        for s in slugs {
            if let Some(f) = folder_map.get(&s) {
                candidate_folders.push((idx.title_for_slug(&s), f.clone(), s, current_group.clone()));
            }
        }
    }

    // Resolve wallpaper + v5 thumb paths in parallel; only probe fallback preview.<ext> if v5 thumb is missing.
    let resolved_items: Vec<(String, String, String, PathBuf, PathBuf, String, String)> =
        candidate_folders
            .par_iter()
            .filter_map(|(raw_label, folder, slug, group)| {
                let img = find_wallpaper(folder).or_else(|| find_wallpaper(&stock.join(slug)))?;
                let (resolved_bg, v5_thumb) = thumb_path_for(&img, &thumb_cache);
                let prev = if !v5_thumb.is_empty() && Path::new(&v5_thumb).is_file() {
                    img.clone()
                } else {
                    find_preview(folder)
                        .or_else(|| find_preview(&stock.join(slug)))
                        .unwrap_or_else(|| img.clone())
                };
                Some((
                    raw_label.clone(),
                    slug.clone(),
                    group.clone(),
                    img,
                    prev,
                    resolved_bg,
                    v5_thumb,
                ))
            })
            .collect();

    let mut mapping: BTreeMap<String, String> = BTreeMap::new();
    let mut keep: HashSet<String> = HashSet::new();
    let mut selected = String::new();
    let mut seen_stems: HashSet<String> = HashSet::new();
    let mut themes_list: Vec<String> = Vec::with_capacity(resolved_items.len());
    let mut symlink_work: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut resolved_cards: Vec<(String, String, String, String, String, String)> =
        Vec::with_capacity(resolved_items.len());
    let mut group_links: Vec<(String, String)> = Vec::new();
    let mut slug_links: Vec<(String, String)> = Vec::with_capacity(resolved_items.len());

    for (raw_label, slug, group, image, fallback_thumb, resolved_bg, v5_thumb) in resolved_items {
        themes_list.push(slug.clone());
        let mut label = sanitize_label(&raw_label);
        if seen_stems.contains(&label) {
            label = format!("{label} — {slug}");
        }
        seen_stems.insert(label.clone());
        let ext = image
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_ascii_lowercase()))
            .unwrap_or_default();
        let file_name = format!("{label}{ext}");
        let link = cache.join(&file_name);
        keep.insert(file_name);

        let needs_link = match fs::read_link(&link) {
            Ok(target) => target != image,
            Err(_) => true,
        };
        if needs_link {
            symlink_work.push((image, link.clone()));
        }

        let link_str = link.to_string_lossy().into_owned();
        mapping.insert(link_str.clone(), slug.clone());
        slug_links.push((slug.clone(), link_str.clone()));
        if mode == "groups" && !group.is_empty() {
            group_links.push((group.clone(), link_str.clone()));
        }
        if slug == current || (mode == "groups" && !group.is_empty() && group == current_group) {
            selected = link_str.clone();
        }
        resolved_cards.push((
            link_str,
            slug,
            resolved_bg,
            v5_thumb,
            fallback_thumb.to_string_lossy().into_owned(),
            String::new(),
        ));
    }

    if !symlink_work.is_empty() {
        let pid = std::process::id();
        symlink_work.par_iter().enumerate().for_each(|(i, (src, dst))| {
            if let Some(name) = dst.file_name().and_then(|s| s.to_str()) {
                let tmp = dst.with_file_name(format!(".{name}.{pid}.{i}"));
                let _ = fs::remove_file(&tmp);
                if symlink(src, &tmp).is_ok() {
                    let _ = fs::rename(&tmp, dst);
                }
            }
        });
    }

    if let Ok(entries) = fs::read_dir(&cache) {
        for e in entries.flatten() {
            let p = e.path();
            if p.symlink_metadata()
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
            {
                if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                    if !keep.contains(name) {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
        }
    }

    themes_list.sort();
    themes_list.dedup();
    let non_empty_groups: BTreeMap<String, Vec<String>> = buckets
        .into_iter()
        .filter(|(g, _)| !g.is_empty())
        .collect();

    let summary = serde_json::json!({
        "total_wallpapers": resolved_total_count,
        "group_count": all_group_names.len(),
        "mode": mode,
        "group": current_group,
        "group_wallpapers": resolved_cards.len(),
    });
    let info = serde_json::json!({
        "themes": themes_list,
        "directory": cache.to_string_lossy(),
        "mode": mode,
        "group": current_group,
        "cards": mapping,
        "groups": non_empty_groups,
        "total_wallpapers": resolved_total_count,
        "group_count": all_group_names.len(),
        "group_wallpapers": resolved_cards.len(),
    });
    atomic_write_str(&metadata_file, &(serde_json::to_string(&summary)? + "\n"))?;

    resolved_cards.sort_by_key(|c| c.0.to_lowercase());
    let mut cached_entries = Vec::with_capacity(resolved_cards.len());
    for (link_str, slug, resolved_bg, v5_thumb, fallback_thumb, _) in resolved_cards {
        let pal = idx.palette_for(&slug);
        cached_entries.push(CachedEntry(
            link_str,
            resolved_bg,
            v5_thumb,
            fallback_thumb,
            pal,
        ));
    }

    let (rows_tsv, thumb_jobs) = build_rows_and_jobs(&cached_entries);
    atomic_write_str(&tsv_file, &rows_tsv)?;
    let jobs_json: Vec<[&str; 2]> = thumb_jobs
        .iter()
        .map(|(a, b)| [a.as_str(), b.as_str()])
        .collect();
    atomic_write_str(&thumb_jobs_file, &serde_json::to_string(&jobs_json)?)?;

    let info_json = serde_json::to_string(&info)?;
    let stamp = SwitcherStamp {
        sigs: SwitcherSigs {
            mode: mode.to_string(),
            group: cache_group_sig,
            names: names_sig,
            groups: groups_sig,
            library: lib_sig,
            user_themes: user_sig,
            stock: stock_sig,
            thumb_cache: thumb_cache_str,
        },
        entries: cached_entries,
        slug_links,
        group_links,
        rows_tsv: rows_tsv.clone(),
        thumb_jobs: thumb_jobs.clone(),
        total_wallpapers: resolved_total_count,
        group_count: all_group_names.len(),
        group_wallpapers: mapping.len(),
        info_json: info_json.clone(),
    };
    if let Ok(encoded) = rkyv::to_bytes::<rkyv::rancor::Error>(&stamp) {
        let _ = atomic_write_bytes(&stamp_rkyv, &encoded, None);
    }

    if prepare_only {
        println!("{info_json}");
        return Ok(None);
    }
    if mapping.is_empty() {
        return Ok(None);
    }

    let chosen = run_menu_images(MenuImagesArgs {
        selected,
        show_labels: true,
        filterable: true,
        lazy_thumbnails: true,
        preload,
        dirs: vec![cache.to_string_lossy().into_owned()],
        precomputed_rows: Some(rows_tsv),
        precomputed_jobs: Some(thumb_jobs),
        ..Default::default()
    })?;
    if let Some(ch) = chosen {
        if let Some(slug) = mapping.get(&ch) {
            return Ok(Some(slug.clone()));
        }
    }
    Ok(None)
}

pub fn run_theme_picker(raw_args: &[String]) -> Result<()> {
    let runtime = paths::xdg_runtime_dir();
    let lock_path = runtime.join("omarchy-theme-picker.lock");
    let pid_path = runtime.join("omarchy-theme-picker.pid");

    let mut lock = FileLock::try_acquire(&lock_path)?;
    if lock.is_none() {
        // Check whether an older holder crashed or is genuinely active.
        let alive = fs::read_to_string(&pid_path)
            .ok()
            .and_then(|s| s.trim().parse::<i32>().ok())
            .is_some_and(pid_is_alive);
        if alive {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(25));
        lock = FileLock::try_acquire(&lock_path)?;
        if lock.is_none() {
            return Ok(());
        }
    }
    let _ = atomic_write_str(&pid_path, &std::process::id().to_string());

    let mut mode = "groups".to_string();
    let mut group = String::new();
    let mut prepare_only = false;
    let mut preload = false;
    let mut i = 0;
    while i < raw_args.len() {
        match raw_args[i].as_str() {
            "--mode" if i + 1 < raw_args.len() => {
                mode = raw_args[i + 1].clone();
                i += 2;
            }
            "--group" if i + 1 < raw_args.len() => {
                group = raw_args[i + 1].clone();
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

    let res = run_theme_switcher(&mode, &group, prepare_only, preload);
    let _ = fs::remove_file(&pid_path);
    if let Some(guard) = lock {
        guard.unlock();
    }

    let choice = match res {
        Ok(Some(c)) if !c.is_empty() => c,
        Ok(_) => return Ok(()),
        Err(e) => {
            send_notification(Some("󰸌"), "Theme Gallery", &format!("Failed to open gallery: {e}"), 3000);
            return Err(e);
        }
    };

    let idx = GalleryIndexCache::load()?;
    let slug = idx.resolve_name(&choice).unwrap_or(choice);
    let status = Command::new("omarchy")
        .args(["theme", "set", &slug])
        .status();
    if status.is_err() || !status.unwrap().success() {
        let _ = Command::new("omarchy-theme-set").arg(&slug).status();
    }
    Ok(())
}

#[derive(Serialize, Deserialize, PartialEq)]
struct BgStamp {
    mode: String,
    group: String,
    groups_sig: Option<StatSig>,
    dirs: Vec<(String, Option<StatSig>)>,
    roots: Vec<Option<StatSig>>,
}

pub fn run_bg_switcher(all_mode: bool, prepare_only: bool) -> Result<Option<String>> {
    let config = paths::omarchy_config_dir();
    let state = paths::omarchy_state_dir().join("current");
    let current_bg = fs::canonicalize(state.join("background"))
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let theme = fs::read_to_string(state.join("theme.name"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    let stock = paths::omarchy_path().join("themes");
    let user_themes = config.join("themes");
    let idx = GalleryIndexCache::load()?;
    let hidden = idx.hidden_defaults(if stock.is_dir() {
        &stock
    } else {
        Path::new("/usr/share/omarchy/themes")
    });
    let current_group = if !theme.is_empty() {
        idx.group_for(&theme).to_string()
    } else {
        String::new()
    };

    let mut dirs: Vec<PathBuf> = vec![
        state.join("theme/backgrounds"),
        config.join("backgrounds").join(&theme),
    ];

    if all_mode || current_group.is_empty() {
        for base in [&user_themes, &stock, Path::new("/usr/share/omarchy/themes")] {
            if let Ok(entries) = fs::read_dir(base) {
                let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
                children.sort();
                for d in children {
                    if d.is_dir() {
                        if let Some(name) = d.file_name().and_then(|s| s.to_str()) {
                            if !hidden.contains(name) {
                                dirs.push(d.join("backgrounds"));
                            }
                        }
                    }
                }
            }
        }
    } else {
        let mut group_slugs: Vec<String> = idx
            .group_slugs(&current_group)
            .into_iter()
            .filter(|s| !hidden.contains(s))
            .collect();
        group_slugs.sort();
        for s in group_slugs {
            for base in [&user_themes, &stock] {
                let bg = base.join(&s).join("backgrounds");
                if bg.is_dir() {
                    dirs.push(bg);
                    break;
                }
            }
        }
    }

    let extra = config.join("backgrounds");
    if let Ok(entries) = fs::read_dir(&extra) {
        let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        children.sort();
        for d in children {
            if d.is_dir() {
                if let Some(name) = d.file_name().and_then(|s| s.to_str()) {
                    if !hidden.contains(name) {
                        dirs.push(d);
                    }
                }
            }
        }
    }
    let home = paths::home_dir();
    dirs.push(home.join("Wallpapers"));
    dirs.push(paths::xdg_data_home().join("caelestia/omarchy-wallpapers"));

    let mut seen_dirs = HashSet::new();
    let valid_dirs: Vec<PathBuf> = dirs
        .into_iter()
        .filter(|d| d.is_dir() && seen_dirs.insert(d.clone()))
        .collect();

    if prepare_only {
        let out = serde_json::json!({
            "directories": valid_dirs.iter().map(|d| d.to_string_lossy()).collect::<Vec<_>>()
        });
        println!("{out}");
        return Ok(None);
    }

    let group_key = if all_mode {
        "all".to_string()
    } else if !current_group.is_empty() {
        short_sha256_12(&current_group)
    } else {
        "ungrouped".to_string()
    };

    let cache_dir = paths::omarchy_cache_dir()
        .join("wallpaper-gallery")
        .join(&group_key);
    fs::create_dir_all(&cache_dir)?;
    let tsv_file = cache_dir.join(".rows.tsv");
    let jobs_file = cache_dir.join(".thumb-jobs.json");
    let stamp_file = cache_dir.join(".cache-stamp.json");
    let cache_thumbs = thumb_cache_dir();

    let current_stamp = BgStamp {
        mode: if all_mode { "all" } else { "group" }.to_string(),
        group: current_group,
        groups_sig: stat_sig(&config.join("theme-groups.json")),
        dirs: valid_dirs
            .iter()
            .map(|d| (d.to_string_lossy().into_owned(), stat_sig(d)))
            .collect(),
        roots: vec![
            stat_sig(&user_themes),
            stat_sig(&stock),
            stat_sig(Path::new("/usr/share/omarchy/themes")),
            stat_sig(&extra),
            stat_sig(&home.join("Wallpapers")),
            stat_sig(&paths::xdg_data_home().join("caelestia/omarchy-wallpapers")),
        ],
    };

    let ttl = cache_ttl_secs();
    let mut rebuild = true;
    if tsv_file.is_file() && stamp_file.is_file() {
        if let Ok(meta) = fs::metadata(&tsv_file) {
            if meta.len() > 0 {
                if let Ok(age) = meta.modified().and_then(|m| SystemTime::now().duration_since(m).map_err(|_| std::io::Error::other("time"))) {
                    if age.as_secs() < ttl {
                        if let Ok(raw) = fs::read_to_string(&stamp_file) {
                            if let Ok(parsed) = serde_json::from_str::<BgStamp>(&raw) {
                                if parsed == current_stamp {
                                    rebuild = false;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if !rebuild && jobs_file.is_file() {
        if let Ok(raw) = fs::read_to_string(&jobs_file) {
            if let Ok(pending) = serde_json::from_str::<Vec<[String; 2]>>(&raw) {
                if !pending.is_empty() {
                    let mut upgraded: HashMap<String, String> = HashMap::new();
                    let mut remaining: Vec<[String; 2]> = Vec::new();
                    for [src, dst] in pending {
                        if Path::new(&dst).is_file() {
                            upgraded.insert(src, dst);
                        } else {
                            remaining.push([src, dst]);
                        }
                    }
                    if !upgraded.is_empty() {
                        if let Ok(tsv_raw) = fs::read_to_string(&tsv_file) {
                            let mut updated = Vec::new();
                            for line in tsv_raw.lines() {
                                if let Some((src, _)) = line.split_once('\t') {
                                    if let Some(dst) = upgraded.get(src) {
                                        updated.push(format!("{src}\t{dst}"));
                                        continue;
                                    }
                                }
                                updated.push(line.to_string());
                            }
                            let _ = atomic_write_str(&tsv_file, &(updated.join("\n") + "\n"));
                            let _ = atomic_write_str(&jobs_file, &serde_json::to_string(&remaining)?);
                        }
                    }
                }
            }
        }
    }

    if rebuild {
        let mut seen_ids: HashSet<(u64, u64)> = HashSet::new();
        let mut rows = Vec::new();
        let mut jobs: Vec<[String; 2]> = Vec::new();

        for folder in &valid_dirs {
            let Ok(entries) = fs::read_dir(folder) else {
                continue;
            };
            let mut paths_list: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            paths_list.sort();
            for p in paths_list {
                if !p.is_file() || !is_image_ext(&p) {
                    continue;
                }
                let Ok(meta) = fs::metadata(&p) else {
                    continue;
                };
                if !seen_ids.insert((meta.dev(), meta.ino())) {
                    continue;
                }
                let (resolved, thumb) = thumb_path_for(&p, &cache_thumbs);
                let target = if !thumb.is_empty() && Path::new(&thumb).is_file() {
                    thumb
                } else {
                    if !thumb.is_empty() {
                        jobs.push([resolved.clone(), thumb]);
                    }
                    resolved.clone()
                };
                rows.push(format!("{resolved}\t{target}"));
            }
        }
        atomic_write_str(
            &tsv_file,
            &(if rows.is_empty() {
                String::new()
            } else {
                rows.join("\n") + "\n"
            }),
        )?;
        atomic_write_str(&jobs_file, &serde_json::to_string(&jobs)?)?;
        atomic_write_str(&stamp_file, &serde_json::to_string(&current_stamp)?)?;
    }

    run_menu_images(MenuImagesArgs {
        selected: current_bg,
        filterable: true,
        lazy_thumbnails: true,
        dirs: vec![cache_dir.to_string_lossy().into_owned()],
        ..Default::default()
    })
}

pub fn run_theme_list() -> Result<()> {
    let config = paths::omarchy_config_dir();
    let stock = paths::omarchy_path().join("themes");
    let user = config.join("themes");
    let idx = GalleryIndexCache::load()?;
    let hidden = idx.hidden_defaults(&stock);
    let (_, names) = count_visible_theme_dirs(&stock, &user, &hidden);
    let mut labels: Vec<String> = names.iter().map(|s| idx.display_name(s)).collect();
    labels.sort_by_key(|a| a.to_lowercase());
    for label in labels {
        println!("{label}");
    }
    Ok(())
}

pub fn run_prewarm(limit: Option<usize>) -> Result<()> {
    let config = paths::omarchy_config_dir();
    let stock = paths::omarchy_path().join("themes");
    let user = config.join("themes");
    let idx = GalleryIndexCache::load()?;
    let hidden = idx.hidden_defaults(&stock);
    let folders = collect_theme_folders(&stock, &user, &hidden);
    let cache = thumb_cache_dir();

    let folder_vals: Vec<&PathBuf> = folders.values().collect();
    let mut jobs: Vec<(String, String)> = folder_vals
        .par_iter()
        .filter_map(|f| {
            let wp = find_wallpaper(f)?;
            let (resolved, dst) = thumb_path_for(&wp, &cache);
            if !dst.is_empty() && !Path::new(&dst).is_file() {
                Some((resolved, dst))
            } else {
                None
            }
        })
        .collect();
    if let Some(max) = limit {
        jobs.truncate(max);
    }
    if !jobs.is_empty() {
        queue_jobs(&jobs, true, 0)?;
    }
    Ok(())
}

fn sha256_file_hex(path: &Path) -> Result<String> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    let d = h.finalize();
    let mut s = String::with_capacity(64);
    for b in d {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    Ok(s)
}

fn label_for_experimental(image: &Path) -> String {
    let parent = image.parent().and_then(|p| p.file_name()).and_then(|s| s.to_str()).unwrap_or("");
    let grandparent = image.parent().and_then(|p| p.parent()).and_then(|p| p.file_name()).and_then(|s| s.to_str()).unwrap_or("");
    if parent == "backgrounds" {
        grandparent.to_string()
    } else if grandparent == "backgrounds" {
        parent.to_string()
    } else if parent == "Wallpapers" {
        "custom".to_string()
    } else {
        parent.to_string()
    }
}

fn walk_sorted(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    children.sort();
    for p in children {
        if p.is_dir() {
            walk_sorted(&p, out);
        } else if is_image_ext(&p) {
            out.push(p);
        }
    }
}

pub fn run_experimental_wallpaper_picker() -> Result<()> {
    let home = paths::home_dir();
    let cache_dir = paths::omarchy_cache_dir();
    fs::create_dir_all(&cache_dir)?;
    let tsv_file = cache_dir.join("experimental-wallpaper-picker.tsv");
    let stamp_file = cache_dir.join("experimental-wallpaper-picker.stamp.json");

    let watched = [
        home.join(".config/omarchy/themes"),
        home.join(".config/omarchy/backgrounds"),
        PathBuf::from("/usr/share/omarchy/themes"),
        home.join("Wallpapers"),
    ];
    let current_stamp: Vec<Option<StatSig>> = watched.iter().map(|p| stat_sig(p)).collect();
    let ttl = cache_ttl_secs();

    let mut rows_text = String::new();
    if tsv_file.is_file() && stamp_file.is_file() {
        if let Ok(meta) = fs::metadata(&tsv_file) {
            if meta.len() > 0 {
                if let Ok(age) = meta.modified().and_then(|m| SystemTime::now().duration_since(m).map_err(|_| std::io::Error::other("time"))) {
                    if age.as_secs() < ttl {
                        if let Ok(raw_stamp) = fs::read_to_string(&stamp_file) {
                            if let Ok(parsed) = serde_json::from_str::<Vec<Option<StatSig>>>(&raw_stamp) {
                                if parsed == current_stamp {
                                    rows_text = fs::read_to_string(&tsv_file).unwrap_or_default();
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if rows_text.is_empty() {
        let mut candidates = Vec::new();
        for base in [&watched[0], &watched[2]] {
            if let Ok(entries) = fs::read_dir(base) {
                let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
                children.sort();
                for td in children {
                    let bg = td.join("backgrounds");
                    if bg.is_dir() {
                        candidates.push(bg);
                    }
                }
            }
        }
        for direct in [&watched[1], &watched[3]] {
            if direct.is_dir() {
                candidates.push(direct.clone());
            }
        }

        let mut all_files = Vec::new();
        for root in candidates {
            walk_sorted(&root, &mut all_files);
        }

        let mut seen_real = HashSet::new();
        let mut seen_keys = HashSet::new();
        let mut size_buckets: HashMap<(String, u64), Vec<PathBuf>> = HashMap::new();
        let mut seen_hashes = HashSet::new();
        let mut rows = Vec::new();

        for image in all_files {
            let Ok(resolved) = fs::canonicalize(&image) else {
                continue;
            };
            if !resolved.is_file() {
                continue;
            }
            let real_str = resolved.to_string_lossy().into_owned();
            if seen_real.contains(&real_str) {
                continue;
            }
            let label = label_for_experimental(&image);
            let fname = image
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let key = (label.clone(), fname);
            if seen_keys.contains(&key) {
                continue;
            }
            let Ok(meta) = fs::metadata(&resolved) else {
                continue;
            };
            let bucket = size_buckets.entry((label.clone(), meta.len())).or_default();
            if !bucket.is_empty() {
                if bucket.len() == 1 {
                    if let Ok(d0) = sha256_file_hex(&bucket[0]) {
                        seen_hashes.insert((label.clone(), d0));
                    }
                }
                if let Ok(d) = sha256_file_hex(&resolved) {
                    if seen_hashes.contains(&(label.clone(), d.clone())) {
                        continue;
                    }
                    seen_hashes.insert((label.clone(), d));
                }
            }
            bucket.push(resolved);
            seen_real.insert(real_str.clone());
            seen_keys.insert(key);
            rows.push((label, real_str));
        }

        rows.sort();
        if !rows.is_empty() {
            rows_text = rows
                .into_iter()
                .map(|(l, p)| format!("{l}\t{p}"))
                .collect::<Vec<_>>()
                .join("\n")
                + "\n";
            atomic_write_str(&tsv_file, &rows_text)?;
            atomic_write_str(&stamp_file, &serde_json::to_string(&current_stamp)?)?;
        }
    }

    if rows_text.is_empty() {
        return Ok(());
    }

    let mut child = Command::new("fuzzel")
        .args(["--dmenu", "--prompt", "Wallpaper: ", "--width", "90", "--lines", "16"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(rows_text.as_bytes())?;
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Ok(());
    }
    let selection = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let Some((_, path)) = selection.split_once('\t') else {
        return Ok(());
    };
    if !Path::new(path).is_file() {
        anyhow::bail!("Selected wallpaper missing: {path}");
    }
    Command::new("omarchy-theme-bg-set").arg(path).status()?;
    let sync_bin = home.join(".local/bin/experimental-wallpaper-sync");
    if sync_bin.is_file() {
        let _ = Command::new(sync_bin).status();
    }
    Ok(())
}
