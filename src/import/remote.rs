// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! File WET di Common Crawl: elenco della raccolta e scaricamento.

use anyhow::{Context, Result};
use flate2::read::MultiGzDecoder;
use std::io::Read;
use std::path::{Path, PathBuf};
use tracing::info;

const COLLINFO: &str = "https://index.commoncrawl.org/collinfo.json";
const DATA: &str = "https://data.commoncrawl.org";

fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().user_agent(crate::crawl::user_agent()).build()?)
}

/// Indirizzi dei file WET della raccolta indicata (vuota = la più recente).
pub async fn wet_urls(collection: &str) -> Result<Vec<String>> {
    let client = client()?;
    let id = if collection.is_empty() {
        let info: serde_json::Value = client.get(COLLINFO).send().await?.error_for_status()?.json().await?;
        info[0]["id"].as_str().context("elenco delle raccolte vuoto")?.to_string()
    } else {
        collection.to_string()
    };
    let paths = client.get(format!("{DATA}/crawl-data/{id}/wet.paths.gz")).send().await?.error_for_status()?.bytes().await?;
    let mut text = String::new();
    MultiGzDecoder::new(&paths[..]).read_to_string(&mut text)?;
    let urls: Vec<String> = text.lines().filter(|l| !l.trim().is_empty()).map(|l| format!("{DATA}/{}", l.trim())).collect();
    anyhow::ensure!(!urls.is_empty(), "nessun file WET nella raccolta {id}");
    info!("raccolta {id}: {} file WET", urls.len());
    Ok(urls)
}

/// Nome del file in fondo all'indirizzo.
pub fn file_name(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or("commoncrawl.warc.wet.gz")
}

/// Scarica un file in `dir` (se non c'è già) e ne restituisce il percorso.
pub async fn download(dir: &Path, url: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let target = dir.join(file_name(url));
    if target.is_file() {
        return Ok(target);
    }
    info!("scarico {url}");
    let mut resp = client()?.get(url).send().await?.error_for_status()?;
    let tmp = target.with_extension("part");
    let mut out = std::fs::File::create(&tmp)?;
    let mut done = 0u64;
    while let Some(chunk) = resp.chunk().await? {
        std::io::Write::write_all(&mut out, &chunk)?;
        done += chunk.len() as u64;
    }
    std::fs::rename(&tmp, &target)?;
    info!("scaricati {} MB", done / 1_048_576);
    Ok(target)
}
