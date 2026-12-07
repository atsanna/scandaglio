// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Backup e ripristino (scandaglio backup, scandaglio ripristina).
//!
//! Il backup salva ciò che non si ricostruisce: l'archivio del crawler e le
//! impostazioni dell'amministrazione (copie coerenti fatte con VACUUM INTO, che
//! funziona anche mentre il motore lavora), la configurazione e i file di stato
//! scritti a mano o dai lavori. Con «completo» anche indice, vettori, qualità e
//! siti simili, per ripartire senza ricalcoli. Tutto in un solo archivio
//! tar compresso con zstd, con un manifesto che ha l'impronta SHA-256 di ogni
//! file. Mappe, modelli e file di Kiwix non entrano: si riscaricano.
//!
//! Il ripristino prima verifica (impronte, integrità dei database) e, solo se
//! confermato, rimette i file; quelli che c'erano non si cancellano ma vanno in
//! una cartella «prima-del-ripristino-<data>» accanto ai dati.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tracing::info;

/// Database copiati con VACUUM INTO (relativi alla cartella dei dati).
const DATABASES: &[&str] = &["crawl.db", "settings.db"];
/// File e cartelle piccoli scritti a mano o dai lavori (relativi ai dati).
const STATE: &[&str] = &[
    "valutazione.toml",
    "valutazione",
    "profili.toml",
    "pianificazione.json",
    "ai-voti.jsonl",
    "kiwix/stato.json",
    "import/importati.txt",
];
/// Parti ricostruibili, solo nel backup completo.
const REBUILDABLE: &[&str] = &["index", "vectors.bin", "quality.bin", "sites.bin", "image_vectors.bin"];
/// File di configurazione accanto all'eseguibile (oltre a quello in uso).
const CONFIG: &[&str] = &["scandaglio.toml", "scandaglio.docker.toml", "seeds.txt", "profili.toml"];

const PREFIX: &str = "scandaglio-";
const SUFFIX: &str = ".tar.zst";

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Entry {
    /// Percorso nell'archivio: «dati/crawl.db», «config/scandaglio.toml».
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

/// Cartella dei backup: backup.dir, relativa alla cartella della configurazione.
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

/// File (anche dentro cartelle) sotto `root`, con il percorso relativo.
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

/// Copia coerente di un database SQLite (anche mentre altri lo scrivono).
fn snapshot(src: &Path, dest: &Path) -> Result<()> {
    let c = rusqlite::Connection::open_with_flags(src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    c.busy_timeout(std::time::Duration::from_secs(120))?;
    c.execute("VACUUM INTO ?1", [dest.to_string_lossy().as_ref()]).with_context(|| format!("copia di {}", src.display()))?;
    Ok(())
}

/// Nome del backup: scandaglio-AAAAMMGG-HHMMSS[-completo].tar.zst.
fn name(full: bool) -> String {
    format!("{PREFIX}{}{}{SUFFIX}", chrono::Local::now().format("%Y%m%d-%H%M%S"), if full { "-completo" } else { "" })
}

/// Fa un backup in `out_dir`; restituisce il file creato. `base`: cartella della
/// configurazione (per i file di configurazione), `config`: il file in uso.
pub fn create(data: &Path, base: &Path, config: Option<&Path>, out_dir: &Path, full: bool) -> Result<PathBuf> {
    std::fs::create_dir_all(out_dir)?;
    let work = out_dir.join(format!(".in-corso-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(work.join("dati"))?;
    let result = (|| -> Result<PathBuf> {
        // (file da mettere nell'archivio, percorso nell'archivio)
        let mut items: Vec<(PathBuf, String)> = Vec::new();
        for db in DATABASES {
            let src = data.join(db);
            if src.exists() {
                let dest = work.join("dati").join(db);
                info!("backup: copia coerente di {db}");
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
                // L'indice si salva com'è: tantivy non riscrive i segmenti già scritti.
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
        info!("backup: {} ({} file, {} MB prima della compressione, {} MB)", file.display(), manifest.files.len(), total >> 20, std::fs::metadata(&file)?.len() >> 20);
        Ok(file)
    })();
    let _ = std::fs::remove_dir_all(&work);
    let file = result?;
    rotate(out_dir, crate::config::current().backup.keep)?;
    Ok(file)
}

/// Backup presenti (dal più recente): nome, dimensione, data di modifica.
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

/// Tiene i `keep` backup più recenti (0 = tutti).
fn rotate(out_dir: &Path, keep: usize) -> Result<()> {
    if keep == 0 {
        return Ok(());
    }
    for (n, _, _) in list(out_dir).into_iter().skip(keep) {
        info!("backup: tolgo il vecchio {n}");
        std::fs::remove_file(out_dir.join(n))?;
    }
    Ok(())
}

/// Esito della verifica di un backup.
pub struct Checked {
    pub manifest: Manifest,
    /// Cartella con i file estratti e verificati.
    pub extracted: PathBuf,
}

/// Estrae e verifica un backup: impronte di tutti i file e integrità dei database.
pub fn verify(archive: &Path, work: &Path) -> Result<Checked> {
    let _ = std::fs::remove_dir_all(work);
    std::fs::create_dir_all(work)?;
    let f = std::fs::File::open(archive).with_context(|| format!("apertura di {}", archive.display()))?;
    let mut tar = tar::Archive::new(zstd::Decoder::new(f)?);
    for e in tar.entries()? {
        let mut e = e?;
        let p = e.path()?.to_path_buf();
        // Solo percorsi relativi semplici: niente «..» né assoluti.
        if p.is_absolute() || p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            bail!("percorso non valido nel backup: {}", p.display());
        }
        e.unpack_in(work)?;
    }
    let manifest: Manifest = serde_json::from_slice(&std::fs::read(work.join("manifesto.json")).context("manifesto mancante")?)?;
    for e in &manifest.files {
        let p = work.join(&e.path);
        let got = sha256_file(&p).with_context(|| format!("{} mancante", e.path))?;
        if got != e.sha256 {
            bail!("{}: impronta diversa da quella del manifesto, backup guasto", e.path);
        }
    }
    for db in DATABASES {
        let p = work.join("dati").join(db);
        if p.exists() {
            let c = rusqlite::Connection::open_with_flags(&p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let ok: String = c.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
            if ok != "ok" {
                bail!("{db}: controllo d'integrità fallito ({ok})");
            }
        }
    }
    Ok(Checked { manifest, extracted: work.to_path_buf() })
}

/// Rimette i file di un backup verificato. Quelli attuali vanno in
/// «prima-del-ripristino-<data>» accanto ai dati; restituisce quella cartella.
pub fn apply(c: &Checked, data: &Path, base: &Path) -> Result<PathBuf> {
    let parent = data.parent().unwrap_or(data);
    let aside = parent.join(format!("prima-del-ripristino-{}", chrono::Local::now().format("%Y%m%d-%H%M%S")));
    std::fs::create_dir_all(aside.join("dati"))?;
    std::fs::create_dir_all(aside.join("config"))?;
    // Parti di primo livello da sostituire per intero (una cartella come l'indice va messa da parte tutta).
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
            std::fs::rename(current, keep).with_context(|| format!("spostamento di {}", current.display()))?;
        }
        // Con i database vanno via anche i loro file -wal e -shm.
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
        std::fs::rename(&from, current).or_else(|_| copy_all(&from, current)).with_context(|| format!("ripristino di {key}"))?;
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

/// Comando «scandaglio ripristina»: senza `yes` verifica soltanto.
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
    info!("ripristino: backup del {when}, {} file{}, verificato (impronte e integrità dei database)", checked.manifest.files.len(), if checked.manifest.full { ", completo" } else { "" });
    if !yes {
        info!("ripristino: solo verifica; per rimettere i file aggiungi --si (quelli attuali vanno in una cartella prima-del-ripristino-…)");
        let _ = std::fs::remove_dir_all(&work);
        return Ok(());
    }
    let aside = apply(&checked, data, base)?;
    let _ = std::fs::remove_dir_all(&work);
    info!("ripristino fatto; i file di prima sono in {}", aside.display());
    if !checked.manifest.full {
        info!("ripristino: il backup non ha l'indice: va ricostruito (scandaglio index, poi scandaglio vettori)");
    }
    info!("ripristino: riavvia il server e l'amministrazione perché leggano i file ripristinati");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Backup e ripristino di una cartella di prova: i file tornano uguali,
    /// quelli di prima restano da parte, un backup guasto si riconosce.
    #[test]
    fn backup_e_ripristino() {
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
        // Dopo il backup cambiano: il ripristino deve rimettere i valori di prima.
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
        // Un byte cambiato: la verifica lo dice.
        let mut bytes = std::fs::read(&file).unwrap();
        let k = bytes.len() / 2;
        bytes[k] ^= 0xff;
        let broken = out.join("guasto.tar.zst");
        std::fs::write(&broken, bytes).unwrap();
        assert!(verify(&broken, &root.join("verifica2")).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
