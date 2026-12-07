// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Backup and restore (scandaglio backup, scandaglio restore).
//!
//! The backup saves what cannot be rebuilt: the crawler store and the
//! administration settings (consistent copies made with VACUUM INTO, which
//! works even while the engine is running), the configuration and the state
//! files written by hand or by jobs. A "full" backup also includes the index,
//! vectors, quality and similar sites, to restart without recomputing. Everything
//! goes into a single zstd-compressed tar archive, with a manifest holding the
//! SHA-256 hash of every file. Maps, models and Kiwix files are not included:
//! they are downloaded again.
//!
//! Restore first verifies (hashes, database integrity) and, only if confirmed,
//! puts the files back; the existing ones are not deleted but moved into a
//! "prima-del-ripristino-<date>" folder next to the data.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tracing::info;

/// Databases copied with VACUUM INTO (relative to the data folder).
const DATABASES: &[&str] = &["crawl.db", "settings.db"];
/// Small files and folders written by hand or by jobs (relative to the data).
const STATE: &[&str] = &[
    "valutazione.toml",
    "valutazione",
    "profili.toml",
    "pianificazione.json",
    "ai-voti.jsonl",
    "kiwix/stato.json",
    "import/importati.txt",
];
/// Rebuildable parts, only in the full backup.
const REBUILDABLE: &[&str] = &["index", "vectors.bin", "quality.bin", "sites.bin", "image_vectors.bin"];
/// Configuration files next to the executable (besides the one in use).
const CONFIG: &[&str] = &["scandaglio.toml", "scandaglio.docker.toml", "seeds.txt", "profili.toml"];

const PREFIX: &str = "scandaglio-";
const SUFFIX: &str = ".tar.zst";

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Entry {
    /// Path in the archive: "dati/crawl.db", "config/scandaglio.toml".
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Manifest {
    pub version: u32,
    pub created_at: i64,
    pub full: bool,
    pub program: String,
    pub files: Vec<Entry>,
}

/// Backup folder: backup.dir, relative to the configuration folder.
pub fn dir(base: &Path) -> PathBuf {
    let d = crate::config::current().backup.dir.trim().to_string();
    let d = if d.is_empty() { "backup".to_string() } else { d };
    let p = PathBuf::from(&d);
    if p.is_absolute() { p } else { base.join(p) }
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Files (including inside folders) under `root`, with their relative path.
fn walk(root: &Path, rel: &Path, out: &mut Vec<(PathBuf, PathBuf)>) -> Result<()> {
    let full = root.join(rel);
    if full.is_dir() {
        let mut names: Vec<_> = std::fs::read_dir(&full)?.flatten().map(|e| e.file_name()).collect();
        names.sort();
        for n in names {
            walk(root, &rel.join(n), out)?;
        }
    } else if full.is_file() {
        out.push((full, rel.to_path_buf()));
    }
    Ok(())
}

/// Consistent copy of an SQLite database (even while others write to it).
fn snapshot(src: &Path, dest: &Path) -> Result<()> {
    let c = rusqlite::Connection::open_with_flags(src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    c.busy_timeout(std::time::Duration::from_secs(120))?;
    c.execute("VACUUM INTO ?1", [dest.to_string_lossy().as_ref()]).with_context(|| format!("copying {}", src.display()))?;
    Ok(())
}

/// Backup name: scandaglio-YYYYMMDD-HHMMSS[-completo].tar.zst.
fn name(full: bool) -> String {
    format!("{PREFIX}{}{}{SUFFIX}", chrono::Local::now().format("%Y%m%d-%H%M%S"), if full { "-completo" } else { "" })
}

/// Makes a backup in `out_dir`; returns the created file. `base`: configuration
/// folder (for the configuration files), `config`: the file in use.
pub fn create(data: &Path, base: &Path, config: Option<&Path>, out_dir: &Path, full: bool) -> Result<PathBuf> {
    std::fs::create_dir_all(out_dir)?;
    let work = out_dir.join(format!(".in-corso-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(work.join("dati"))?;
    let result = (|| -> Result<PathBuf> {
        // (file to put in the archive, path in the archive)
        let mut items: Vec<(PathBuf, String)> = Vec::new();
        for db in DATABASES {
            let src = data.join(db);
            if src.exists() {
                let dest = work.join("dati").join(db);
                info!("backup: consistent copy of {db}");
                snapshot(&src, &dest)?;
                items.push((dest, format!("dati/{db}")));
            }
        }
        let mut extra: Vec<&str> = STATE.to_vec();
        if full {
            extra.extend_from_slice(REBUILDABLE);
        }
        for rel in extra {
            let mut files = Vec::new();
            walk(data, Path::new(rel), &mut files)?;
            for (abs, r) in files {
                // The index is saved as it is: tantivy does not rewrite segments already written.
                if r.file_name().is_some_and(|n| n == ".tantivy-writer.lock" || n == ".tantivy-meta.lock") {
                    continue;
                }
                items.push((abs, format!("dati/{}", r.to_string_lossy())));
            }
        }
        let mut configs: Vec<PathBuf> = CONFIG.iter().map(|n| base.join(n)).filter(|p| p.is_file()).collect();
        if let Some(c) = config.filter(|c| c.is_file()) {
            if !configs.iter().any(|p| p.file_name() == c.file_name()) {
                configs.push(c.to_path_buf());
            }
        }
        for c in configs {
            let n = c.file_name().unwrap_or_default().to_string_lossy().to_string();
            items.push((c, format!("config/{n}")));
        }
        let mut files = Vec::new();
        for (abs, path) in &items {
            files.push(Entry { path: path.clone(), size: std::fs::metadata(abs)?.len(), sha256: sha256_file(abs)? });
        }
        let manifest = Manifest { version: 1, created_at: chrono::Utc::now().timestamp(), full, program: env!("CARGO_PKG_VERSION").into(), files };
        let file = out_dir.join(name(full));
        let part = file.with_extension("part");
        {
            let out = std::fs::File::create(&part)?;
            let enc = zstd::Encoder::new(out, 3)?.auto_finish();
            let mut tar = tar::Builder::new(enc);
            let m = serde_json::to_vec_pretty(&manifest)?;
            let mut h = tar::Header::new_gnu();
            h.set_size(m.len() as u64);
            h.set_mode(0o644);
            h.set_mtime(manifest.created_at as u64);
            h.set_cksum();
            tar.append_data(&mut h, "manifesto.json", m.as_slice())?;
            for (abs, path) in &items {
                tar.append_path_with_name(abs, path)?;
            }
            tar.into_inner()?;
        }
        std::fs::rename(&part, &file)?;
        let total: u64 = manifest.files.iter().map(|e| e.size).sum();
        info!("backup: {} ({} files, {} MB before compression, {} MB)", file.display(), manifest.files.len(), total >> 20, std::fs::metadata(&file)?.len() >> 20);
        Ok(file)
    })();
    let _ = std::fs::remove_dir_all(&work);
    let file = result?;
    rotate(out_dir, crate::config::current().backup.keep)?;
    Ok(file)
}

/// Existing backups (newest first): name, size, modification time.
pub fn list(out_dir: &Path) -> Vec<(String, u64, i64)> {
    let mut v: Vec<(String, u64, i64)> = std::fs::read_dir(out_dir)
        .map(|it| {
            it.flatten()
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    let m = e.metadata().ok()?;
                    (n.starts_with(PREFIX) && n.ends_with(SUFFIX)).then(|| {
                        let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
                        (n, m.len(), t)
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v
}

/// Keeps the `keep` most recent backups (0 = all).
fn rotate(out_dir: &Path, keep: usize) -> Result<()> {
    if keep == 0 {
        return Ok(());
    }
    for (n, _, _) in list(out_dir).into_iter().skip(keep) {
        info!("backup: removing the old {n}");
        std::fs::remove_file(out_dir.join(n))?;
    }
    Ok(())
}

/// Result of verifying a backup.
pub struct Checked {
    pub manifest: Manifest,
    /// Folder with the extracted and verified files.
    pub extracted: PathBuf,
}

/// Extracts and verifies a backup: hashes of all files and database integrity.
pub fn verify(archive: &Path, work: &Path) -> Result<Checked> {
    let _ = std::fs::remove_dir_all(work);
    std::fs::create_dir_all(work)?;
    let f = std::fs::File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let mut tar = tar::Archive::new(zstd::Decoder::new(f)?);
    for e in tar.entries()? {
        let mut e = e?;
        let p = e.path()?.to_path_buf();
        // Only simple relative paths: no ".." and no absolute paths.
        if p.is_absolute() || p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            bail!("invalid path in the backup: {}", p.display());
        }
        e.unpack_in(work)?;
    }
    let manifest: Manifest = serde_json::from_slice(&std::fs::read(work.join("manifesto.json")).context("manifest missing")?)?;
    for e in &manifest.files {
        let p = work.join(&e.path);
        let got = sha256_file(&p).with_context(|| format!("{} missing", e.path))?;
        if got != e.sha256 {
            bail!("{}: hash differs from the manifest, backup corrupted", e.path);
        }
    }
    for db in DATABASES {
        let p = work.join("dati").join(db);
        if p.exists() {
            let c = rusqlite::Connection::open_with_flags(&p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let ok: String = c.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
            if ok != "ok" {
                bail!("{db}: integrity check failed ({ok})");
            }
        }
    }
    Ok(Checked { manifest, extracted: work.to_path_buf() })
}

/// Puts back the files of a verified backup. The current ones are moved into
/// "prima-del-ripristino-<date>" next to the data; returns that folder.
pub fn apply(c: &Checked, data: &Path, base: &Path) -> Result<PathBuf> {
    let parent = data.parent().unwrap_or(data);
    let aside = parent.join(format!("prima-del-ripristino-{}", chrono::Local::now().format("%Y%m%d-%H%M%S")));
    std::fs::create_dir_all(aside.join("dati"))?;
    std::fs::create_dir_all(aside.join("config"))?;
    // Top-level parts to replace entirely (a folder such as the index is set aside as a whole).
    let mut tops: Vec<(String, PathBuf, PathBuf)> = Vec::new();
    for e in &c.manifest.files {
        let (area, rest) = e.path.split_once('/').unwrap_or(("", e.path.as_str()));
        let (root, keep) = match area {
            "dati" => (data, aside.join("dati")),
            "config" => (base, aside.join("config")),
            _ => continue,
        };
        let first = rest.split('/').next().unwrap_or(rest);
        let key = format!("{area}/{first}");
        if !tops.iter().any(|(k, _, _)| *k == key) {
            tops.push((key, root.join(first), keep.join(first)));
        }
    }
    for (_, current, keep) in &tops {
        if current.exists() {
            std::fs::rename(current, keep).with_context(|| format!("moving {}", current.display()))?;
        }
        // Together with the databases, their -wal and -shm files go too.
        for ext in ["-wal", "-shm"] {
            let side = PathBuf::from(format!("{}{ext}", current.display()));
            if side.exists() {
                std::fs::rename(&side, PathBuf::from(format!("{}{ext}", keep.display())))?;
            }
        }
    }
    for (key, current, _) in &tops {
        let from = c.extracted.join(key);
        if let Some(p) = current.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::rename(&from, current).or_else(|_| copy_all(&from, current)).with_context(|| format!("restoring {key}"))?;
    }
    Ok(aside)
}

fn copy_all(from: &Path, to: &Path) -> Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)?.flatten() {
            copy_all(&e.path(), &to.join(e.file_name()))?;
        }
    } else {
        std::fs::copy(from, to)?;
    }
    Ok(())
}

/// The "scandaglio restore" command: without `yes` it only verifies.
pub fn restore(data: &Path, base: &Path, archive: &Path, yes: bool) -> Result<()> {
    let work = dir(base).join(format!(".verifica-{}", std::process::id()));
    let checked = verify(archive, &work);
    let checked = match checked {
        Ok(c) => c,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&work);
            return Err(e);
        }
    };
    let when = chrono::DateTime::from_timestamp(checked.manifest.created_at, 0).map(|d| d.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string()).unwrap_or_default();
    info!("restore: backup of {when}, {} files{}, verified (hashes and database integrity)", checked.manifest.files.len(), if checked.manifest.full { ", full" } else { "" });
    if !yes {
        info!("restore: verification only; to put the files back add --yes (the current ones go into a prima-del-ripristino-… folder)");
        let _ = std::fs::remove_dir_all(&work);
        return Ok(());
    }
    let aside = apply(&checked, data, base)?;
    let _ = std::fs::remove_dir_all(&work);
    info!("restore done; the previous files are in {}", aside.display());
    if !checked.manifest.full {
        info!("restore: the backup has no index: it must be rebuilt (scandaglio index, then scandaglio vectors)");
    }
    info!("restore: restart the server and the administration so they read the restored files");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Backup and restore of a test folder: the files come back identical,
    /// the previous ones are kept aside, a corrupted backup is detected.
    #[test]
    fn backup_and_restore() {
        let root = std::env::temp_dir().join(format!("scandaglio-backup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (data, base, out) = (root.join("data"), root.clone(), root.join("backup"));
        std::fs::create_dir_all(data.join("kiwix")).unwrap();
        let c = crate::store::open(&data.join("crawl.db")).unwrap();
        c.execute("INSERT INTO urls(id, url, host, depth, status) VALUES (1, 'https://a.it/', 'a.it', 0, 1)", []).unwrap();
        drop(c);
        std::fs::write(data.join("valutazione.toml"), "prova = 1").unwrap();
        std::fs::write(data.join("kiwix/stato.json"), "{}").unwrap();
        std::fs::write(base.join("scandaglio.toml"), "[crawl]").unwrap();
        let file = create(&data, &base, None, &out, false).unwrap();
        assert!(file.file_name().unwrap().to_string_lossy().starts_with(PREFIX));
        assert_eq!(list(&out).len(), 1);
        // They change after the backup: restore must put back the previous values.
        std::fs::write(data.join("valutazione.toml"), "cambiato").unwrap();
        let c = crate::store::open(&data.join("crawl.db")).unwrap();
        c.execute("DELETE FROM urls", []).unwrap();
        drop(c);
        let checked = verify(&file, &root.join("verifica")).unwrap();
        assert!(checked.manifest.files.iter().any(|e| e.path == "dati/crawl.db"));
        assert!(checked.manifest.files.iter().any(|e| e.path == "config/scandaglio.toml"));
        let aside = apply(&checked, &data, &base).unwrap();
        assert_eq!(std::fs::read_to_string(data.join("valutazione.toml")).unwrap(), "prova = 1");
        assert_eq!(std::fs::read_to_string(aside.join("dati/valutazione.toml")).unwrap(), "cambiato");
        let c = crate::store::open(&data.join("crawl.db")).unwrap();
        let n: i64 = c.query_row("SELECT count(*) FROM urls", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        drop(c);
        // One byte changed: verification reports it.
        let mut bytes = std::fs::read(&file).unwrap();
        let k = bytes.len() / 2;
        bytes[k] ^= 0xff;
        let broken = out.join("guasto.tar.zst");
        std::fs::write(&broken, bytes).unwrap();
        assert!(verify(&broken, &root.join("verifica2")).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
