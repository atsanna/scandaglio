// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Resumable download of large files (satellite cells, OSM extracts): data is
//! written to <file>.part and, if the connection drops, the download resumes
//! where it left off with a Range request, up to 20 spaced-out attempts.

use anyhow::{bail, Result};
use std::path::Path;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tracing::{info, warn};

pub fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(crate::crawl::user_agent())
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .build()?)
}

/// Downloads `url` into `dest` (which appears only once the download is
/// complete); `label` is used in the progress messages, every 512 MB. Returns
/// the number of bytes.
pub async fn download(client: &reqwest::Client, url: &str, dest: &Path, label: &str) -> Result<u64> {
    let part = dest.with_extension(format!("{}.part", dest.extension().and_then(|e| e.to_str()).unwrap_or("")));
    let mut tries = 0u32;
    loop {
        let have = tokio::fs::metadata(&part).await.map(|m| m.len()).unwrap_or(0);
        match attempt(client, url, &part, have, label).await {
            Ok(n) => {
                tokio::fs::rename(&part, dest).await?;
                return Ok(n);
            }
            Err(e) if tries < 20 => {
                tries += 1;
                warn!("{label}: {e:#}; resuming from {} MB (attempt {tries})", tokio::fs::metadata(&part).await.map(|m| m.len() >> 20).unwrap_or(0));
                tokio::time::sleep(Duration::from_secs(u64::from(tries.min(6)) * 5)).await;
            }
            Err(e) => return Err(e),
        }
    }
}

async fn attempt(client: &reqwest::Client, url: &str, part: &Path, have: u64, label: &str) -> Result<u64> {
    let mut req = client.get(url);
    if have > 0 {
        req = req.header("Range", format!("bytes={have}-"));
    }
    let mut resp = req.send().await?;
    let status = resp.status();
    let resumed = status == reqwest::StatusCode::PARTIAL_CONTENT;
    if !status.is_success() {
        bail!("HTTP response {status}");
    }
    // The server does not resume (200 instead of 206): start over.
    let mut f = if resumed {
        tokio::fs::OpenOptions::new().append(true).open(part).await?
    } else {
        tokio::fs::File::create(part).await?
    };
    let mut n = if resumed { have } else { 0 };
    while let Some(chunk) = resp.chunk().await? {
        f.write_all(&chunk).await?;
        let before = n;
        n += chunk.len() as u64;
        if n >> 29 != before >> 29 {
            info!("{label}: downloaded {} MB", n >> 20);
        }
    }
    f.flush().await?;
    Ok(n)
}
