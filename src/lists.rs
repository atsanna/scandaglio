// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! External lists, downloaded into the data folder (data/liste/) and never
//! bundled with the program: the adult sites of the UT1 list from the
//! University of Toulouse, used by SafeSearch, and the third-party trackers of
//! EasyPrivacy (GPLv3 or CC BY-SA 3.0 license), used to demote pages that have them.

use crate::index::safesearch::LIST;
use anyhow::{Context, Result};
use std::io::Read;
use std::path::Path;
use tracing::{info, warn};

const UT1_ADULT: &str = "https://dsi.ut-capitole.fr/blacklists/download/adult.tar.gz";

/// Downloads the lists named by `which` ("safesearch", "tracker"; None = all).
/// If one of the two fails, the other is still tried.
pub async fn update(data: &Path, which: Option<&str>) -> Result<()> {
    let which = which.map(str::to_ascii_lowercase);
    let (safe, track) = match which.as_deref() {
        None | Some("tutte") | Some("all") => (true, true),
        Some("safesearch") => (true, false),
        Some("tracker") | Some("trackers") => (false, true),
        Some(o) => anyhow::bail!("unknown list: {o} (safesearch, tracker or tutte)"),
    };
    let mut errors = Vec::new();
    if safe {
        if let Err(e) = update_safesearch(data).await {
            warn!("SafeSearch list not updated: {e:#}");
            errors.push(format!("SafeSearch: {e:#}"));
        }
    }
    if track {
        let url = crate::config::current().crawl.tracker_list.clone();
        if let Err(e) = update_trackers(data, &url).await {
            warn!("tracker list not updated: {e:#}");
            errors.push(format!("tracker: {e:#}"));
        }
    }
    anyhow::ensure!(errors.is_empty(), "{}", errors.join("; "));
    Ok(())
}

fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().user_agent(crate::crawl::user_agent()).build()?)
}

/// Writes atomically: readers never see the list half-written.
fn write_atomic(target: &Path, text: &str) -> Result<()> {
    std::fs::create_dir_all(target.parent().unwrap())?;
    let tmp = target.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, target)?;
    Ok(())
}

/// Downloads the list, extracts the domain list and saves it in data/liste/adult.txt.
pub async fn update_safesearch(data: &Path) -> Result<usize> {
    info!("downloading the SafeSearch list from {UT1_ADULT}");
    let resp = client()?.get(UT1_ADULT).send().await?.error_for_status()?;
    let bytes = resp.bytes().await?;
    info!("downloaded {} MB, extracting the domains", bytes.len() / (1024 * 1024));
    let target = data.join(LIST);
    let data_owned = target.clone();
    let count = tokio::task::spawn_blocking(move || -> Result<usize> {
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(&bytes[..]));
        for entry in archive.entries()? {
            let mut e = entry?;
            let path = e.path()?.to_string_lossy().into_owned();
            if path.ends_with("/domains") {
                let mut text = String::new();
                e.read_to_string(&mut text)?;
                write_atomic(&data_owned, &text)?;
                return Ok(text.lines().filter(|l| !l.trim().is_empty()).count());
            }
        }
        anyhow::bail!("the downloaded archive does not contain the domain list")
    })
    .await
    .context("extraction interrupted")??;
    info!("SafeSearch list updated: {count} domains in {}", target.display());
    Ok(count)
}

/// Downloads the tracker list (Adblock Plus format), keeps only the rules by
/// domain or domain with path, and saves it in data/liste/tracker.txt.
/// It applies to pages downloaded from the next crawl on.
pub async fn update_trackers(data: &Path, url: &str) -> Result<usize> {
    info!("downloading the tracker list from {url}");
    let text = client()?.get(url).send().await?.error_for_status()?.text().await?;
    anyhow::ensure!(text.trim_start().starts_with("[Adblock") || text.contains("\n||"), "the downloaded list is not in Adblock Plus format");
    let rules = tokio::task::spawn_blocking(move || crate::trackers::easylist::reduce(&text)).await?;
    anyhow::ensure!(rules.len() >= 100, "the downloaded list has only {} usable rules", rules.len());
    let target = data.join(crate::trackers::LIST);
    let header = format!("# Per-domain rules from {url}\n# License of the list: see the header of the original (EasyPrivacy: GPLv3 or CC BY-SA 3.0).\n");
    write_atomic(&target, &(header + &rules.join("\n") + "\n"))?;
    info!("tracker list updated: {} rules in {}", rules.len(), target.display());
    Ok(rules.len())
}
