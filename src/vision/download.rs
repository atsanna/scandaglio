// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Scaricamento del modello immagini–testo (scandaglio modello immagini) da
//! Hugging Face in data/models/<nome>/: ripreso da dove si era fermato se
//! interrotto, con dimensione e impronta SHA-256 controllate quando Hugging
//! Face le dichiara (i pesi sì, i file piccoli solo la dimensione).

use super::model::{model_dir, FILES};
use anyhow::{Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use tracing::{info, warn};

#[derive(Deserialize)]
struct Entry {
    path: String,
    size: Option<u64>,
    lfs: Option<Lfs>,
}

#[derive(Deserialize)]
struct Lfs {
    oid: String,
}

/// Dimensione e impronta attese di ogni file, se Hugging Face risponde.
async fn expected(client: &reqwest::Client, model: &str) -> HashMap<String, (Option<u64>, Option<String>)> {
    let url = format!("https://huggingface.co/api/models/{model}/tree/main");
    let list: Option<Vec<Entry>> = async { client.get(&url).send().await.ok()?.error_for_status().ok()?.json().await.ok() }.await;
    match list {
        Some(l) => l.into_iter().map(|e| (e.path, (e.size, e.lfs.map(|x| x.oid)))).collect(),
        None => {
            warn!("elenco dei file del modello non disponibile: scarico senza controllare dimensioni e impronte");
            HashMap::new()
        }
    }
}

fn sha256_of(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Scarica i file mancanti del modello `model` (nome su Hugging Face).
pub async fn download(data: &Path, model: &str) -> Result<()> {
    let model = model.trim().trim_matches('/');
    anyhow::ensure!(model.contains('/') && !model.contains(".."), "images.model deve essere un nome Hugging Face come «autore/modello»");
    let dir = model_dir(data, model);
    std::fs::create_dir_all(&dir)?;
    let client = crate::maps::fetch::client()?;
    let want = expected(&client, model).await;
    for f in FILES {
        let target = dir.join(f);
        if target.is_file() {
            info!("{f}: già presente");
            continue;
        }
        let url = format!("https://huggingface.co/{model}/resolve/main/{f}");
        let n = crate::maps::fetch::download(&client, &url, &target, f).await.with_context(|| format!("scaricamento di {url}"))?;
        let (size, sha) = want.get(f).cloned().unwrap_or((None, None));
        if let Some(size) = size.filter(|s| *s != n) {
            let _ = std::fs::remove_file(&target);
            anyhow::bail!("{f}: {n} byte invece di {size}: file tolto, riprova");
        }
        if let Some(sha) = sha {
            let t = target.clone();
            let got = tokio::task::spawn_blocking(move || sha256_of(&t)).await??;
            if got != sha {
                let _ = std::fs::remove_file(&target);
                anyhow::bail!("{f}: impronta SHA-256 diversa da quella dichiarata: file tolto, riprova");
            }
            info!("{f}: impronta SHA-256 verificata");
        }
        info!("{f}: {} MB", n / 1_048_576);
    }
    info!("modello immagini pronto in {}", dir.display());
    Ok(())
}
