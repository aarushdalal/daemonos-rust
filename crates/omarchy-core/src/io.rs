use anyhow::{Context, Result};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StatSig {
    pub mtime_ns: i128,
    pub size: u64,
}

pub fn stat_sig(path: &Path) -> Option<StatSig> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(StatSig {
        mtime_ns: mtime.as_nanos() as i128,
        size: meta.len(),
    })
}

pub fn atomic_write_bytes(path: &Path, data: &[u8], mode: Option<u32>) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("create parent dir {}", parent.display()))?;
    }
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let tmp_path = path.with_file_name(format!(".{name}.{pid}.{nanos}.tmp"));

    let write_res = (|| -> Result<()> {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .with_context(|| format!("open temp {}", tmp_path.display()))?;
        f.write_all(data)?;
        if let Some(m) = mode {
            f.set_permissions(fs::Permissions::from_mode(m))?;
        }
        drop(f);
        fs::rename(&tmp_path, path)
            .with_context(|| format!("rename {} -> {}", tmp_path.display(), path.display()))?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

pub fn atomic_write_str(path: &Path, text: &str) -> Result<()> {
    atomic_write_bytes(path, text.as_bytes(), None)
}

pub struct FileLock {
    file: File,
    _path: PathBuf,
}

impl FileLock {
    pub fn try_acquire(path: &Path) -> Result<Option<Self>> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(path)?;
        let fd = file.as_raw_fd();
        // Ensure child processes never inherit lock FD.
        unsafe {
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        let rc = unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            Ok(Some(Self {
                file,
                _path: path.to_path_buf(),
            }))
        } else {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
                Ok(None)
            } else {
                Err(err.into())
            }
        }
    }

    pub fn acquire_blocking(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(path)?;
        let fd = file.as_raw_fd();
        unsafe {
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        let rc = unsafe { libc::flock(fd, libc::LOCK_EX) };
        if rc == 0 {
            Ok(Self {
                file,
                _path: path.to_path_buf(),
            })
        } else {
            Err(std::io::Error::last_os_error().into())
        }
    }

    pub fn unlock(self) {
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
        drop(self.file);
    }
}

pub fn pid_is_alive(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    let rc = unsafe { libc::kill(pid, 0) };
    if rc == 0 {
        return true;
    }
    let err = std::io::Error::last_os_error().raw_os_error();
    err == Some(libc::EPERM)
}

/// Wait efficiently via kernel inotify until `target_file` exists or is written,
/// running `health_check` periodically every `health_interval` without busy polling.
pub fn wait_for_file_inotify<F>(
    target_file: &Path,
    health_interval: Duration,
    mut health_check: F,
) -> Result<bool>
where
    F: FnMut() -> bool,
{
    if target_file.exists() {
        return Ok(true);
    }
    let parent = target_file
        .parent()
        .context("target file must have a parent directory")?;
    let target_name = target_file
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");

    let inotify_fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if inotify_fd < 0 {
        return Err(std::io::Error::last_os_error().into());
    }

    struct FdGuard(i32);
    impl Drop for FdGuard {
        fn drop(&mut self) {
            unsafe {
                libc::close(self.0);
            }
        }
    }
    let _guard = FdGuard(inotify_fd);

    let c_dir = std::ffi::CString::new(parent.to_string_lossy().as_bytes())?;
    let mask = libc::IN_CREATE
        | libc::IN_CLOSE_WRITE
        | libc::IN_MOVED_TO
        | libc::IN_ATTRIB
        | libc::IN_DELETE_SELF;
    let wd = unsafe { libc::inotify_add_watch(inotify_fd, c_dir.as_ptr(), mask) };
    if wd < 0 {
        return Err(std::io::Error::last_os_error().into());
    }

    // Re-check after adding watch to close race window.
    if target_file.exists() {
        return Ok(true);
    }

    let mut buf = [0u8; 4096];
    let mut last_health = Instant::now();

    loop {
        let elapsed = last_health.elapsed();
        let wait_ms = if elapsed >= health_interval {
            0
        } else {
            (health_interval - elapsed).as_millis().min(i32::MAX as u128) as i32
        };

        let mut pfd = libc::pollfd {
            fd: inotify_fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let rc = unsafe { libc::poll(&mut pfd, 1, wait_ms) };
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err.into());
        }

        if rc > 0 && (pfd.revents & libc::POLLIN) != 0 {
            loop {
                let n = unsafe {
                    libc::read(inotify_fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len())
                };
                if n <= 0 {
                    break;
                }
                let mut offset = 0usize;
                let n = n as usize;
                while offset + std::mem::size_of::<libc::inotify_event>() <= n {
                    let ev = unsafe {
                        &*(buf.as_ptr().add(offset) as *const libc::inotify_event)
                    };
                    let name_len = ev.len as usize;
                    let header_sz = std::mem::size_of::<libc::inotify_event>();
                    if offset + header_sz + name_len > n {
                        break;
                    }
                    if name_len > 0 {
                        let name_bytes = &buf[offset + header_sz..offset + header_sz + name_len];
                        let name_end = name_bytes
                            .iter()
                            .position(|&b| b == 0)
                            .unwrap_or(name_bytes.len());
                        if let Ok(name_str) = std::str::from_utf8(&name_bytes[..name_end]) {
                            if name_str == target_name && target_file.exists() {
                                return Ok(true);
                            }
                        }
                    } else if (ev.mask & libc::IN_DELETE_SELF) != 0 {
                        return Ok(false);
                    }
                    offset += header_sz + name_len;
                }
            }
            if target_file.exists() {
                return Ok(true);
            }
        }

        if last_health.elapsed() >= health_interval {
            last_health = Instant::now();
            if target_file.exists() {
                return Ok(true);
            }
            if !health_check() {
                return Ok(false);
            }
        }
    }
}
