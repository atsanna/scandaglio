//! Liste esterne. Per ora una: i siti per adulti della lista UT1
//! dell'Università di Tolosa, usata da SafeSearch.

use crate::index::safesearch::LIST;
use anyhow::{Context, Result};
use std::io::Read;
use std::path::Path;
use tracing::info;

const UT1_ADULT: &str = "https://dsi.ut-capitole.fr/blacklists/download/adult.tar.gz";

/// Scarica la lista, ne estrae l'elenco dei domini e lo salva in data/liste/adult.txt.
pub async fn update_safesearch(data: &Path) -> Result<usize> {
    info!("scarico la lista SafeSearch da {UT1_ADULT}");
    let client = reqwest::Client::builder().user_agent(crate::crawl::user_agent()).build()?;
    let resp = client.get(UT1_ADULT).send().await?.error_for_status()?;
    let bytes = resp.bytes().await?;
    info!("scaricati {} MB, estraggo i domini", bytes.len() / (1024 * 1024));
    let target = data.join(LIST);
    std::fs::create_dir_all(target.parent().unwrap())?;
    let data_owned = target.clone();
    let count = tokio::task::spawn_blocking(move || -> Result<usize> {
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(&bytes[..]));
        for entry in archive.entries()? {
            let mut e = entry?;
            let path = e.path()?.to_string_lossy().into_owned();
            if path.ends_with("/domains") {
                let mut text = String::new();
                e.read_to_string(&mut text)?;
                let tmp = data_owned.with_extension("tmp");
                std::fs::write(&tmp, &text)?;
                std::fs::rename(&tmp, &data_owned)?;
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
