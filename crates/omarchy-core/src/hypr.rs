use anyhow::{Context, Result};
use std::env;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use crate::paths;

pub struct HyprClient {
    socket_path: PathBuf,
}

impl HyprClient {
    pub fn from_env() -> Option<Self> {
        let sig = env::var("HYPRLAND_INSTANCE_SIGNATURE")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(Self::discover_latest_signature)?;
        let sock = paths::xdg_runtime_dir()
            .join("hypr")
            .join(sig)
            .join(".socket.sock");
        if sock.exists() {
            Some(Self { socket_path: sock })
        } else {
            None
        }
    }

    fn discover_latest_signature() -> Option<String> {
        let dir = paths::xdg_runtime_dir().join("hypr");
        let entries = std::fs::read_dir(dir).ok()?;
        let mut best: Option<(std::time::SystemTime, String)> = None;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.join(".socket.sock").exists() {
                continue;
            }
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            let name = entry.file_name().to_string_lossy().into_owned();
            if best.as_ref().is_none_or(|(t, _)| mtime > *t) {
                best = Some((mtime, name));
            }
        }
        best.map(|(_, n)| n)
    }

    pub fn request(&self, command: &str) -> Result<String> {
        let mut stream = UnixStream::connect(&self.socket_path)
            .with_context(|| format!("connect {}", self.socket_path.display()))?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
        stream.write_all(command.as_bytes())?;
        let mut out = String::new();
        stream.read_to_string(&mut out)?;
        Ok(out)
    }

    pub fn monitors_json(&self) -> Result<serde_json::Value> {
        let raw = self.request("j/monitors")?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn clients_json(&self) -> Result<serde_json::Value> {
        let raw = self.request("j/clients")?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn dispatch(&self, args: &str) -> Result<String> {
        self.request(&format!("dispatch {args}"))
    }
}
