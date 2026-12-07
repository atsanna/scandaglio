// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Download of the image–text model (scandaglio model images) from
//! Hugging Face into data/models/<name>/: resumed where it stopped if
//! interrupted, with size and SHA-256 digest checked when Hugging Face
//! declares them (the weights have both, small files only the size).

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

/// Expected size and digest of each file, if Hugging Face answers.
async fn expected(client: &reqwest::Client, model: &str) -> HashMap<String, (Option<u64>, Option<String>)> {
    let url = format!("https://huggingface.co/api/models/{model}/tree/main");
    let list: Option<Vec<Entry>> = async { client.get(&url).send().await.ok()?.error_for_status().ok()?.json().await.ok() }.await;
    match list {
        Some(l) => l.into_iter().map(|e| (e.path, (e.size, e.lfs.map(|x| x.oid)))).collect(),
        None => {
            warn!("model file list not available: downloading without checking sizes and digests");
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

/// Downloads the missing files of model `model` (name on Hugging Face).
pub async fn download(data: &Path, model: &str) -> Result<()> {
    let model = model.trim().trim_matches('/');
    anyhow::ensure!(model.contains('/') && !model.contains(".."), "images.model must be a Hugging Face name such as \"author/model\"");
    let dir = model_dir(data, model);
    std::fs::create_dir_all(&dir)?;
    let client = crate::maps::fetch::client()?;
    let want = expected(&client, model).await;
    for f in FILES {
        let target = dir.join(f);
        if target.is_file() {
            info!("{f}: already present");
            continue;
        }
        let url = format!("https://huggingface.co/{model}/resolve/main/{f}");
        let n = crate::maps::fetch::download(&client, &url, &target, f).await.with_context(|| format!("downloading {url}"))?;
        let (size, sha) = want.get(f).cloned().unwrap_or((None, None));
        if let Some(size) = size.filter(|s| *s != n) {
            let _ = std::fs::remove_file(&target);
            anyhow::bail!("{f}: {n} bytes instead of {size}: file removed, try again");
        }
        if let Some(sha) = sha {
            let t = target.clone();
            let got = tokio::task::spawn_blocking(move || sha256_of(&t)).await??;
            if got != sha {
                let _ = std::fs::remove_file(&target);
                anyhow::bail!("{f}: SHA-256 digest differs from the declared one: file removed, try again");
            }
            info!("{f}: SHA-256 digest verified");
        }
        info!("{f}: {} MB", n / 1_048_576);
    }
    info!("image model ready in {}", dir.display());
    Ok(())
}
