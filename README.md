# daemonos-rust

Native Rust workspace replacing performance-critical Python and Bash runtime paths across DaemonOS / Omarchy without changing UI design or config formats.

## Crates

- `omarchy-core` — shared path resolution (`HOME`, `XDG_*`), atomic writes, colors/TOML parsing, IPC, and Hyprland helpers
- `omarchy-screensaver` — GTK4 + Cairo (`cairo-rs`/`pangocairo`) + GLES3 (`GLArea`/`glow`) screensaver rendering 18 Cairo modes and 24 procedural GPU shader modes, MPRIS/CAVA visualizer, preview/ambient/study modes
- `omarchy-gallery` — fast theme picker, switcher, background switcher, menu image indexer, and thumbnail cache (`rkyv`, `rayon`, parallel C-turbo/JPEG/PNG scaling)
- `omarchy-theme` — fast theme switching (`omarchy-theme-set`, `omarchy-theme-set-templates`, `omarchy-theme-color`, `omarchy-gtk4-theme-sync`)
- `omarchy-flow` — task-aware telemetry & power policy engine for `daemon-flow`
- `omarchy-timemachine` — content-addressed snapshot/diff/restore engine (`omarchy-config-timemachine`)
- `omarchy-trackpad` — lightweight evdev 4-finger tap media daemon (`2.3 MB` RSS idle)
- `omarchy-tools` — native `daemonos-backup-check`, `omarchy-lock-prepare`, `omarchy-lock-gen-aurora`, `omarchy-reminder`, plus fast-path CLI handlers for `omarchy-cloud-sync` and `omarchy-study-focus`

## Build & Install

```bash
cargo test --workspace
cargo build --release --workspace
mkdir -p ~/.local/lib/daemonos-rust
cp target/release/omarchy-{flow,gallery,screensaver,theme,timemachine,tools,trackpad} ~/.local/lib/daemonos-rust/
```
