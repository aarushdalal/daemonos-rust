# Changelog

## v1.0.1 — 2026-12-08

### Theme Gallery Cold-Start Optimizations (`omarchy-gallery`)
- **Zero-Copy `rkyv` Index & Stamp Lookups:** Added `GalleryIndexCache` in `index.rs` (`rkyv::access` over aligned `index.rkyv`, eliminating 2,548-entry HashMap heap allocations on every invocation) and binary `.cache-stamp.rkyv` in `switcher.rs` (replacing JSON stamp parses up to `1.67 MB`).
- **Unified `groups` / `switcher` Caches & Minimal Cold Scans:** Stopped hashing `current_group` into `groups` and `switcher` cache folders (eliminating cache invalidations when switching groups: warm `--mode switcher` dropped `2230.59 ms -> 43.93 ms`, **50.8x faster**). Scoped `--mode themes` cold misses to active-group directories (~25 instead of 2,548) and `--mode groups` cold misses to ~92 cover/ungrouped directories (`357.68 ms -> 118.32 ms` full cold miss, **3.0x faster**).
- **Parallel Resolution & Skip Redundant Probes:** Parallelized `find_wallpaper` / `thumb_path_for` / symlink creation via `rayon`, skipped redundant `preview.*` probes when `.webp` thumbnails already exist, and passed precomputed rows/jobs straight to `menu_images.rs`.

## v1.0.0 — 2026-12-07

### Highlights
- Initial unified Rust workspace (`omarchy-core`, `omarchy-screensaver`, `omarchy-gallery`, `omarchy-theme`, `omarchy-flow`, `omarchy-timemachine`, `omarchy-trackpad`, `omarchy-tools`).
- **Theme Switching & Gallery:** `omarchy-theme-set` (`2385 ms -> 64 ms`, `37x`), `omarchy-gtk4-theme-sync` (`317 ms -> 17 ms`, `18.3x`), `omarchy-menu-images --prepare-only` (`138 ms -> 50 ms`, `2.7x`).
- **Utilities & Telemetry:** `omarchy-config-timemachine` (`21.7x`), `omarchy-study-focus status` (`21.5x`), `omarchy-reminder list --json` (`9.7x`), `omarchy-lock-prepare` (`7.9x`), `daemonos-backup-check` (`6.8x`), `omarchy-flow` CPU time (`-72.7%`), `omarchy-trackpad` idle RSS (`17.2 MB -> 4.1 MB`).
- **Screensaver (`gtk4-rs` + `cairo-rs` + `glow`):** 14–21% lower CPU load in Cairo modes and 18–27% lower RSS across Cairo and GPU GLES3 modes.

### Reliability Fixes
- Fixed `RefCell already borrowed` panic in `omarchy-screensaver` when invoking `toggle_visualizer` or `dismiss` callbacks from GTK input controllers (`window.rs` / `app.rs`).
- Reset `SIGPIPE` to `SIG_DFL` in CLI entrypoints so piping output (`| head`) exits cleanly instead of aborting.
- Scrubbed hardcoded user/host fallback strings in `omarchy-core/src/paths.rs` and `omarchy-screensaver`.
