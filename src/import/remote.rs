// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Common Crawl WET files: listing a crawl and downloading.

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

/// URLs of the WET files of the given crawl (empty = the most recent).
pub async fn wet_urls(collection: &str) -> Result<Vec<String>> {
    let client = client()?;
    let id = if collection.is_empty() {
        let info: serde_json::Value = client.get(COLLINFO).send().await?.error_for_status()?.json().await?;
        info[0]["id"].as_str().context("empty list of crawls")?.to_string()
    } else {
        collection.to_string()
    };
    let paths = client.get(format!("{DATA}/crawl-data/{id}/wet.paths.gz")).send().await?.error_for_status()?.bytes().await?;
    let mut text = String::new();
    MultiGzDecoder::new(&paths[..]).read_to_string(&mut text)?;
    let urls: Vec<String> = text.lines().filter(|l| !l.trim().is_empty()).map(|l| format!("{DATA}/{}", l.trim())).collect();
    anyhow::ensure!(!urls.is_empty(), "no WET files in crawl {id}");
    info!("crawl {id}: {} WET files", urls.len());
    Ok(urls)
}

/// File name at the end of the URL.
pub fn file_name(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or("commoncrawl.warc.wet.gz")
}

/// Downloads a file into `dir` (unless already there) and returns its path.
pub async fn download(dir: &Path, url: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let target = dir.join(file_name(url));
    if target.is_file() {
        return Ok(target);
    }
    info!("downloading {url}");
    let mut resp = client()?.get(url).send().await?.error_for_status()?;
    let tmp = target.with_extension("part");
    let mut out = std::fs::File::create(&tmp)?;
    let mut done = 0u64;
    while let Some(chunk) = resp.chunk().await? {
        std::io::Write::write_all(&mut out, &chunk)?;
        done += chunk.len() as u64;
    }
    std::fs::rename(&tmp, &target)?;
    info!("downloaded {} MB", done / 1_048_576);
    Ok(target)
}
