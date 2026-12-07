// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Blocchi fra processi sulla cartella dei dati: un blocco del kernel sul file
//! (flock), che vale anche fra il computer e i container che montano la stessa
//! cartella e si libera da solo quando il processo finisce, anche se termina
//! male. Nel file c'è il numero del processo, solo per i messaggi.

use anyhow::Result;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::Path;

/// Lavori che scrivono nell'archivio o nell'indice: uno alla volta.
pub const WRITER: &str = "lavoro.lock";
/// Calcolo dei vettori semantici: uno alla volta.
pub const VECTORS: &str = "vectors.lock";

pub struct Lock(#[allow(dead_code)] File);

fn open(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)
}

fn pid_in(path: &Path) -> u32 {
    std::fs::read_to_string(path).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

impl Lock {
    /// Prende il blocco `name` in `data`, o spiega chi lo tiene.
    pub fn take(data: &Path, name: &str, what: &str) -> Result<Lock> {
        std::fs::create_dir_all(data)?;
        let path = data.join(name);
        let mut f = open(&path)?;
        match f.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => anyhow::bail!("{what}: c'è già un lavoro in corso su questi dati (processo {})", pid_in(&path)),
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
        f.set_len(0)?;
        write!(f, "{}", std::process::id())?;
        Ok(Lock(f))
    }

    /// Chi tiene il blocco adesso, se qualcuno (il numero del processo, se si sa).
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
    fn un_solo_lavoro() {
        let dir = std::env::temp_dir().join(format!("scandaglio-lock-{}", std::process::id()));
        let a = Lock::take(&dir, "t.lock", "prova").unwrap();
        assert_eq!(Lock::holder(&dir, "t.lock"), Some(std::process::id()));
        assert!(Lock::take(&dir, "t.lock", "prova").is_err(), "secondo blocco mentre il primo è tenuto");
        drop(a);
        assert!(Lock::holder(&dir, "t.lock").is_none());
        std::fs::write(dir.join("t.lock"), "999999999").unwrap();
        assert!(Lock::take(&dir, "t.lock", "prova").is_ok(), "file rimasto da un processo finito");
        let _ = std::fs::remove_dir_all(dir);
    }
}
