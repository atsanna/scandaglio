// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Liste esterne, scaricate nella cartella dei dati (data/liste/) e mai
//! incluse nel programma: i siti per adulti della lista UT1 dell'Università di
//! Tolosa, usata da SafeSearch, e i tracker di terze parti di EasyPrivacy
//! (licenza GPLv3 o CC BY-SA 3.0), usati per abbassare le pagine che ne hanno.

use crate::index::safesearch::LIST;
use anyhow::{Context, Result};
use std::io::Read;
use std::path::Path;
use tracing::{info, warn};

const UT1_ADULT: &str = "https://dsi.ut-capitole.fr/blacklists/download/adult.tar.gz";

/// Scarica le liste indicate da `which` ("safesearch", "tracker"; None = tutte).
/// Se una delle due non riesce si prova comunque l'altra.
pub async fn update(data: &Path, which: Option<&str>) -> Result<()> {
    let which = which.map(str::to_ascii_lowercase);
    let (safe, track) = match which.as_deref() {
        None | Some("tutte") | Some("all") => (true, true),
        Some("safesearch") => (true, false),
        Some("tracker") | Some("trackers") => (false, true),
        Some(o) => anyhow::bail!("lista sconosciuta: {o} (safesearch, tracker o tutte)"),
    };
    let mut errors = Vec::new();
    if safe {
        if let Err(e) = update_safesearch(data).await {
            warn!("lista SafeSearch non aggiornata: {e:#}");
            errors.push(format!("SafeSearch: {e:#}"));
        }
    }
    if track {
        let url = crate::config::current().crawl.tracker_list.clone();
        if let Err(e) = update_trackers(data, &url).await {
            warn!("lista dei tracker non aggiornata: {e:#}");
            errors.push(format!("tracker: {e:#}"));
        }
    }
    anyhow::ensure!(errors.is_empty(), "{}", errors.join("; "));
    Ok(())
}

fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().user_agent(crate::crawl::user_agent()).build()?)
}

/// Scrive in modo atomico: chi legge la lista non la vede mai a metà.
fn write_atomic(target: &Path, text: &str) -> Result<()> {
    std::fs::create_dir_all(target.parent().unwrap())?;
    let tmp = target.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, target)?;
    Ok(())
}

/// Scarica la lista, ne estrae l'elenco dei domini e lo salva in data/liste/adult.txt.
pub async fn update_safesearch(data: &Path) -> Result<usize> {
    info!("scarico la lista SafeSearch da {UT1_ADULT}");
    let resp = client()?.get(UT1_ADULT).send().await?.error_for_status()?;
    let bytes = resp.bytes().await?;
    info!("scaricati {} MB, estraggo i domini", bytes.len() / (1024 * 1024));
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
        anyhow::bail!("l'archivio scaricato non contiene l'elenco dei domini")
    })
    .await
    .context("estrazione interrotta")??;
    info!("lista SafeSearch aggiornata: {count} domini in {}", target.display());
    Ok(count)
}

/// Scarica la lista dei tracker (formato Adblock Plus), tiene le sole regole
/// per dominio o dominio con percorso e la salva in data/liste/tracker.txt.
/// Vale per le pagine scaricate dal prossimo crawl.
pub async fn update_trackers(data: &Path, url: &str) -> Result<usize> {
    info!("scarico la lista dei tracker da {url}");
    let text = client()?.get(url).send().await?.error_for_status()?.text().await?;
    anyhow::ensure!(text.trim_start().starts_with("[Adblock") || text.contains("\n||"), "la lista scaricata non è in formato Adblock Plus");
    let rules = tokio::task::spawn_blocking(move || crate::trackers::easylist::reduce(&text)).await?;
    anyhow::ensure!(rules.len() >= 100, "la lista scaricata ha solo {} regole utili", rules.len());
    let target = data.join(crate::trackers::LIST);
    let header = format!("# Regole per dominio da {url}\n# Licenza della lista: vedi l'intestazione dell'originale (EasyPrivacy: GPLv3 o CC BY-SA 3.0).\n");
    write_atomic(&target, &(header + &rules.join("\n") + "\n"))?;
    info!("lista dei tracker aggiornata: {} regole in {}", rules.len(), target.display());
    Ok(rules.len())
}
