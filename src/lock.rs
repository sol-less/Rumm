use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use crate::plan::Step;
use std::path::{Path, PathBuf};

pub const DEFAULT_PATH: &str = "/var/lib/pacman/db.lck";

pub fn lock_path(dbpath: Option<&str>) -> PathBuf {
    match dbpath {
        Some(d) => Path::new(d).join("db.lck"),
        None => PathBuf::from(DEFAULT_PATH),
    }
}

pub fn needs_lock(steps: &[Step]) -> bool {
    steps.iter().any(|s| s.op.mutates() && !s.info_only)
}

pub fn peek(path: &Path) -> Option<String> {
    if path.exists() && !is_stale(path) {
        Some(format!("{} exists, another package manager may be running", path.display()))
    } else {
        None
    }
}

pub struct Lock {
    path: PathBuf,
}

impl Lock {
    pub fn acquire(path: &Path) -> Result<Lock, String> {
        for _ in 0..2 {
            match OpenOptions::new().write(true).create_new(true).open(path) {
                Ok(mut f) => {
                    let _ = write!(f, "{}", std::process::id());
                    return Ok(Lock { path: path.to_path_buf() });
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                    if is_stale(path) {
                        let _ = fs::remove_file(path);
                        continue;
                    }
                    return Err(format!(
                        "unable to lock database: {} exists, another package manager may be running (if not, remove it)",
                        path.display()
                    ));
                }
                Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                    return Err(format!("permission denied creating {} (run as root)", path.display()));
                }
                Err(e) => return Err(format!("could not create {}: {e}", path.display())),
            }
        }
        Err(format!("could not acquire {}", path.display()))
    }
}

fn is_stale(path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    match text.trim().parse::<u32>() {
        Ok(pid) => !Path::new(&format!("/proc/{pid}")).exists(),
        Err(_) => false,
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("rumm-test-{}-{name}", std::process::id()));
        let _ = fs::remove_file(&p);
        p
    }

    #[test]
    fn second_acquire_fails_until_dropped() {
        let p = tmp("held");
        let a = Lock::acquire(&p).unwrap();
        assert!(Lock::acquire(&p).is_err());
        drop(a);
        assert!(!p.exists());
        assert!(Lock::acquire(&p).is_ok());
    }

    #[test]
    fn empty_foreign_lock_is_respected() {
        let p = tmp("foreign");
        fs::write(&p, "").unwrap();
        assert!(Lock::acquire(&p).is_err());
        assert!(p.exists());
        fs::remove_file(&p).unwrap();
    }

    #[test]
    fn path_and_need() {
        assert_eq!(lock_path(None), PathBuf::from("/var/lib/pacman/db.lck"));
        assert_eq!(lock_path(Some("/tmp/db")), PathBuf::from("/tmp/db/db.lck"));
        let mk = |op, info_only| Step {
            op,
            targets: vec![],
            info_only,
            scope: crate::plan::Scope::Main,
        };
        use crate::plan::Op;
        assert!(needs_lock(&[mk(Op::Install, false)]));
        assert!(!needs_lock(&[mk(Op::Install, true)]));
        assert!(!needs_lock(&[mk(Op::Search, false)]));
    }

    #[test]
    fn dead_pid_lock_is_cleared() {
        let p = tmp("stale");
        fs::write(&p, "4294967295").unwrap();
        let l = Lock::acquire(&p);
        assert!(l.is_ok());
    }
}
