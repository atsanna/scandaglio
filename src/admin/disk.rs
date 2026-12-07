// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Spazio su disco per la Panoramica: la cartella dei dati divisa nelle sue
//! parti, le cartelle in più di admin.disk_dirs (per esempio ollama, con i
//! modelli del docker-compose) e lo spazio libero sul disco. Calcolato in
//! background con gli altri conteggi (stats_cache), perché percorrere decine di
//! GB di file richiede qualche secondo.

use std::path::{Path, PathBuf};

/// Una riga: chiave del catalogo (o nome della cartella) e byte.
#[derive(Clone, Debug)]
pub struct Item {
    pub key: String,
    pub label_is_key: bool,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Disk {
    pub data: u64,
    pub parts: Vec<Item>,
    pub extra: Vec<Item>,
    /// Liberi e totali sul disco della cartella dei dati.
    pub free: Option<(u64, u64)>,
}

/// Dimensione di un file o di una cartella con tutto il suo contenuto (senza seguire i collegamenti).
pub fn tree_size(p: &Path) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
    if m.is_file() {
        return m.len();
    }
    if !m.is_dir() {
        return 0;
    }
    std::fs::read_dir(p).map(|it| it.flatten().map(|e| tree_size(&e.path())).sum()).unwrap_or(0)
}

/// Parti della cartella dei dati: (chiave, nomi dei file o cartelle che la compongono).
const PARTS: &[(&str, &[&str])] = &[
    ("index", &["index"]),
    ("crawl", &["crawl.db", "crawl.db-wal", "crawl.db-shm"]),
    ("vectors", &["vectors.bin", "sites.bin", "quality.bin", "image_vectors.bin"]),
    ("maps", &["mappe"]),
    ("models", &["models"]),
    ("thumbs", &["thumbs"]),
    ("import", &["import"]),
    ("logs", &["logs"]),
];

pub fn compute(data: &Path, base: Option<&Path>, extra_dirs: &[String]) -> Disk {
    let total = tree_size(data);
    let mut parts: Vec<Item> = PARTS
        .iter()
        .map(|(k, names)| Item { key: format!("admin.disk.{k}"), label_is_key: true, bytes: names.iter().map(|n| tree_size(&data.join(n))).sum() })
        .filter(|i| i.bytes > 0)
        .collect();
    let known: u64 = parts.iter().map(|i| i.bytes).sum();
    if total > known {
        parts.push(Item { key: "admin.disk.other".into(), label_is_key: true, bytes: total - known });
    }
    parts.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    let extra = extra_dirs
        .iter()
        .filter(|d| !d.trim().is_empty())
        .map(|d| {
            let p = PathBuf::from(d.trim());
            let p = if p.is_absolute() { p } else { base.map(|b| b.join(&p)).unwrap_or(p) };
            Item { key: d.trim().to_string(), label_is_key: false, bytes: tree_size(&p) }
        })
        .collect();
    let free = rustix::fs::statvfs(data).ok().map(|s| (s.f_bavail * s.f_frsize, s.f_blocks * s.f_frsize));
    Disk { data: total, parts, extra, free }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimensioni() {
        let dir = std::env::temp_dir().join(format!("scandaglio-disk-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("index/sub")).unwrap();
        std::fs::write(dir.join("index/sub/a"), vec![0u8; 1000]).unwrap();
        std::fs::write(dir.join("crawl.db"), vec![0u8; 500]).unwrap();
        std::fs::write(dir.join("strano"), vec![0u8; 7]).unwrap();
        let d = compute(&dir, None, &[]);
        assert_eq!(d.data, 1507);
        assert_eq!(d.parts[0].key, "admin.disk.index");
        assert_eq!(d.parts.iter().find(|i| i.key == "admin.disk.other").map(|i| i.bytes), Some(7));
        let _ = std::fs::remove_dir_all(dir);
    }
}
