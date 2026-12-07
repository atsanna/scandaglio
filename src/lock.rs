// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Inter-process locks on the data folder: a kernel lock on the file (flock),
//! which also works between the host and containers mounting the same folder,
//! and is released by itself when the process ends, even if it crashes. The
//! file contains the process id, only for messages.

use anyhow::Result;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::Path;

/// Jobs that write to the store or the index: one at a time.
pub const WRITER: &str = "lavoro.lock";
/// Semantic vector computation: one at a time.
pub const VECTORS: &str = "vectors.lock";

pub struct Lock(#[allow(dead_code)] File);

fn open(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)
}

fn pid_in(path: &Path) -> u32 {
    std::fs::read_to_string(path).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

impl Lock {
    /// Takes the lock `name` in `data`, or explains who holds it.
    pub fn take(data: &Path, name: &str, what: &str) -> Result<Lock> {
        std::fs::create_dir_all(data)?;
        let path = data.join(name);
        let mut f = open(&path)?;
        match f.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => anyhow::bail!("{what}: a job is already running on this data (process {})", pid_in(&path)),
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
        f.set_len(0)?;
        write!(f, "{}", std::process::id())?;
        Ok(Lock(f))
    }

    /// Who holds the lock now, if anyone (the process id, if known).
    pub fn holder(data: &Path, name: &str) -> Option<u32> {
        let path = data.join(name);
        let f = File::open(&path).ok()?;
        match f.try_lock_shared() {
            Ok(()) => None,
            Err(TryLockError::WouldBlock) => Some(pid_in(&path)),
            Err(TryLockError::Error(_)) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_job() {
        let dir = std::env::temp_dir().join(format!("scandaglio-lock-{}", std::process::id()));
        let a = Lock::take(&dir, "t.lock", "prova").unwrap();
        assert_eq!(Lock::holder(&dir, "t.lock"), Some(std::process::id()));
        assert!(Lock::take(&dir, "t.lock", "prova").is_err(), "second lock while the first is held");
        drop(a);
        assert!(Lock::holder(&dir, "t.lock").is_none());
        std::fs::write(dir.join("t.lock"), "999999999").unwrap();
        assert!(Lock::take(&dir, "t.lock", "prova").is_ok(), "file left over by a finished process");
        let _ = std::fs::remove_dir_all(dir);
    }
}
