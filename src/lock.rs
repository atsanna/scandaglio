//! Blocchi fra processi sulla cartella dei dati: un file col numero del
//! processo, tolto alla fine. Un blocco lasciato da un processo terminato si
//! riconosce (il processo non esiste più) e si riprende.

use anyhow::Result;
use std::path::{Path, PathBuf};

/// Lavori che scrivono nell'archivio o nell'indice: uno alla volta.
pub const WRITER: &str = "lavoro.lock";
/// Calcolo dei vettori semantici: uno alla volta.
pub const VECTORS: &str = "vectors.lock";

pub struct Lock(PathBuf);

impl Lock {
    /// Prende il blocco `name` in `data`, o spiega chi lo tiene.
    pub fn take(data: &Path, name: &str, what: &str) -> Result<Lock> {
        std::fs::create_dir_all(data)?;
        let path = data.join(name);
        if let Some(pid) = std::fs::read_to_string(&path).ok().and_then(|s| s.trim().parse::<u32>().ok()) {
            let alive = Path::new(&format!("/proc/{pid}")).exists() && pid != std::process::id();
            anyhow::ensure!(!alive, "{what}: c'è già un lavoro in corso su questi dati (processo {pid})");
        }
        std::fs::write(&path, std::process::id().to_string())?;
        Ok(Lock(path))
    }

    /// Chi tiene il blocco adesso, se qualcuno.
    pub fn holder(data: &Path, name: &str) -> Option<u32> {
        let pid: u32 = std::fs::read_to_string(data.join(name)).ok()?.trim().parse().ok()?;
        Path::new(&format!("/proc/{pid}")).exists().then_some(pid)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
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
        drop(a);
        assert!(Lock::holder(&dir, "t.lock").is_none());
        std::fs::write(dir.join("t.lock"), "999999999").unwrap();
        assert!(Lock::take(&dir, "t.lock", "prova").is_ok(), "blocco di un processo morto");
        let _ = std::fs::remove_dir_all(dir);
    }
}
