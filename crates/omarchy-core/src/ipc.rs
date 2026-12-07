use anyhow::{bail, Result};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::paths;

fn resolve_wayland_display() -> Option<String> {
    if let Ok(v) = std::env::var("WAYLAND_DISPLAY") {
        if !v.is_empty() {
            return Some(v);
        }
    }
    let dir = paths::xdg_runtime_dir();
    let entries = std::fs::read_dir(dir).ok()?;
    let mut best: Option<(std::time::SystemTime, String)> = None;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("wayland-") || name.ends_with(".lock") {
            continue;
        }
        let mtime = e
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        if best.as_ref().is_none_or(|(t, _)| mtime > *t) {
            best = Some((mtime, name));
        }
    }
    best.map(|(_, n)| n)
}

fn run_qs_once(shell_dir: &Path, args: &[&str], timeout: Duration) -> Result<String> {
    let mut cmd = Command::new("qs");
    cmd.arg("ipc")
        .arg("-n")
        .arg("-p")
        .arg(shell_dir)
        .arg("call")
        .arg("--")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if let Some(wl) = resolve_wayland_display() {
        cmd.env("WAYLAND_DISPLAY", wl);
    }

    let mut child = cmd.spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            let mut stdout = String::new();
            let mut stderr = String::new();
            if let Some(mut out) = child.stdout.take() {
                let _ = out.read_to_string(&mut stdout);
            }
            if let Some(mut err) = child.stderr.take() {
                let _ = err.read_to_string(&mut stderr);
            }
            if status.success() {
                return Ok(stdout);
            }
            let msg = stderr.trim();
            bail!(
                "qs ipc exited {}: {}",
                status.code().unwrap_or(-1),
                if msg.is_empty() { stdout.trim() } else { msg }
            );
        }
        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            bail!("omarchy-shell is not responding (timeout {:?})", timeout);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn qs_ipc_call(args: &[&str], timeout: Duration) -> Result<String> {
    let primary = paths::shell_dir();
    match run_qs_once(&primary, args, timeout) {
        Ok(out) => Ok(out),
        Err(first_err) => {
            let fallback: PathBuf = paths::omarchy_path().join("shell");
            if fallback != primary && fallback.join("shell.qml").is_file() {
                if let Ok(out) = run_qs_once(&fallback, args, timeout) {
                    return Ok(out);
                }
            }
            // Retry primary once after a brief yield in case Quickshell was mid-frame.
            std::thread::sleep(Duration::from_millis(25));
            run_qs_once(&primary, args, timeout).map_err(|_| first_err)
        }
    }
}

pub fn send_notification(glyph: Option<&str>, summary: &str, body: &str, timeout_ms: i32) {
    if let Some(g) = glyph {
        if Command::new("omarchy-notification-send")
            .args(["-g", g, "-t", &timeout_ms.to_string(), summary, body])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
        {
            return;
        }
    }
    let _ = Command::new("notify-send")
        .args(["-t", &timeout_ms.to_string(), summary, body])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
