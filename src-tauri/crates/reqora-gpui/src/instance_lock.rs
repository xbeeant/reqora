//! Single-instance mutex for the GPUI desktop shell.
//!
//! Two GPUI processes writing the same `~/.reqora` snapshot would race on
//! `workspace_rev` and clobber each other's autosaves. acquire an exclusive
//! lock file before opening the window and remove it on clean exit.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct InstanceLock {
    path: PathBuf,
    acquired: bool,
}

/// Acquire the single-instance lock inside `dir`. Returns an error when another
/// live process already holds it; a stale lock from a dead PID is reclaimed.
pub fn acquire_instance_lock_in(dir: &Path) -> Result<InstanceLock, String> {
    fs::create_dir_all(dir).map_err(|error| format!("无法创建实例锁目录: {error}"))?;
    let path = dir.join(".gpui-instance.lock");
    for attempt in 0..2 {
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let _ = writeln!(file, "{}", std::process::id());
                return Ok(InstanceLock {
                    path,
                    acquired: true,
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if attempt == 0 && is_stale(&path) {
                    let _ = fs::remove_file(&path);
                    continue;
                }
                return Err("Reqora 已在运行：同一工作区不允许多个 GPUI 实例同时写入".into());
            }
            Err(error) => return Err(format!("无法创建实例锁: {error}")),
        }
    }
    Err("无法获取实例锁".into())
}

/// Acquire the lock in the machine-local Reqora data directory.
pub fn acquire_instance_lock() -> Result<InstanceLock, String> {
    let dir = reqora_lib::paths::app_data_dir()?;
    acquire_instance_lock_in(&dir)
}

fn is_stale(path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return true;
    };
    let Ok(pid) = text.trim().parse::<i32>() else {
        return true;
    };
    if pid <= 0 {
        return true;
    }
    !pid_alive(pid)
}

#[cfg(unix)]
fn pid_alive(pid: i32) -> bool {
    // SAFETY: kill(pid, 0) only probes process existence and never delivers a signal.
    unsafe {
        libc::kill(pid, 0) == 0
            || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
}

#[cfg(not(unix))]
fn pid_alive(_pid: i32) -> bool {
    true
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        if self.acquired
            && let Ok(text) = fs::read_to_string(&self.path)
            && text.trim() == std::process::id().to_string()
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_instance_lock_blocks_second_acquisition_and_releases_on_drop() {
        let dir = std::env::temp_dir().join(format!("reqora-instance-lock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        {
            let first = acquire_instance_lock_in(&dir).expect("first instance acquires lock");
            assert!(dir.join(".gpui-instance.lock").exists());
            let second = acquire_instance_lock_in(&dir);
            assert!(second.is_err(), "second instance must be rejected");
            drop(first);
        }
        assert!(
            !dir.join(".gpui-instance.lock").exists(),
            "lock must be released on drop"
        );
        acquire_instance_lock_in(&dir).expect("lock can be re-acquired after clean exit");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_lock_from_dead_pid_is_reclaimed() {
        let dir = std::env::temp_dir().join(format!("reqora-stale-lock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(".gpui-instance.lock"), "999999\n").unwrap();
        let lock = acquire_instance_lock_in(&dir).expect("stale lock reclaimed");
        drop(lock);
        let _ = fs::remove_dir_all(&dir);
    }
}
