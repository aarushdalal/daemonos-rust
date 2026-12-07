use std::env;
use std::path::PathBuf;

pub fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

pub fn xdg_config_home() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"))
}

pub fn xdg_cache_home() -> PathBuf {
    env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".cache"))
}

pub fn xdg_state_home() -> PathBuf {
    env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local/state"))
}

pub fn xdg_data_home() -> PathBuf {
    env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local/share"))
}

pub fn xdg_runtime_dir() -> PathBuf {
    if let Some(dir) = env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/run/user/{uid}"))
}

pub fn omarchy_path() -> PathBuf {
    if let Some(p) = env::var_os("OMARCHY_PATH").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    let local = xdg_data_home().join("omarchy");
    if local.is_dir() {
        local
    } else {
        PathBuf::from("/usr/share/omarchy")
    }
}

pub fn shell_dir() -> PathBuf {
    if let Some(p) = env::var_os("OMARCHY_SHELL_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    let local = xdg_data_home().join("omarchy/shell");
    if local.join("shell.qml").is_file() {
        local
    } else {
        omarchy_path().join("shell")
    }
}

pub fn omarchy_config_dir() -> PathBuf {
    xdg_config_home().join("omarchy")
}

pub fn omarchy_state_dir() -> PathBuf {
    xdg_state_home().join("omarchy")
}

pub fn omarchy_cache_dir() -> PathBuf {
    xdg_cache_home().join("omarchy")
}
