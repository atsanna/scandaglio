// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Catalogo dei pacchetti di Kiwix (OPDS), tenuto in data/kiwix/catalogo.json e
//! riletto al massimo una volta al giorno. Si tengono solo i tipi di pacchetto che
//! l'import sa trasformare in indirizzi veri, riconosciuti dalla cartella di
//! scaricamento (…/zim/<tipo>/…): i progetti Wikimedia, Stack Exchange, DevDocs e
//! i siti archiviati con zimit.

use anyhow::{Context, Result};
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Tipi importabili: cartelle di scaricamento del catalogo.
pub const PROJECTS: &[&str] = &[
    "wikipedia", "wikivoyage", "wiktionary", "wikiquote", "wikisource", "wikibooks", "wikiversity", "vikidia", "stack_exchange", "devdocs", "zimit",
];

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Entry {
    /// Nome del pacchetto senza versione: «wikipedia_it_all».
    pub name: String,
    /// Versione: «nopic», «mini», «maxi» o vuota.
    pub flavour: String,
    /// Lingua ISO 639-3 del catalogo («ita»).
    pub lang: String,
    pub title: String,
    /// Tipo: la cartella di scaricamento («wikipedia», «stack_exchange», «zimit»…).
    pub category: String,
    /// Data di pubblicazione (AAAA-MM-GG).
    pub date: String,
    pub articles: u64,
    /// Byte del file ZIM.
    pub size: u64,
    /// Indirizzo diretto del file ZIM (un mirror vicino, con ripresa).
    pub url: String,
}

impl Entry {
    /// Chiave del pacchetto in kiwix.packages: «wikipedia_it_all_nopic».
    pub fn key(&self) -> String {
        if self.flavour.is_empty() { self.name.clone() } else { format!("{}_{}", self.name, self.flavour) }
    }

    pub fn file_name(&self) -> String {
        self.url.rsplit('/').next().unwrap_or_default().to_string()
    }

    /// Versione del file: «2026-11» dal nome (…_2026-11.zim), altrimenti la data.
    pub fn version(&self) -> String {
        let f = self.file_name();
        f.trim_end_matches(".zim").rsplit('_').next().filter(|v| v.len() == 7 && v.as_bytes()[4] == b'-').map(str::to_string).unwrap_or_else(|| self.date.clone())
    }
}

#[derive(Serialize, Deserialize, Default, Debug)]
pub struct Catalog {
    pub fetched_at: i64,
    pub entries: Vec<Entry>,
}

fn path(data: &Path) -> PathBuf {
    super::dir(data).join("catalogo.json")
}

impl Catalog {
    /// Il catalogo salvato (anche vecchio), se c'è.
    pub fn load(data: &Path) -> Option<Catalog> {
        serde_json::from_str(&std::fs::read_to_string(path(data)).ok()?).ok()
    }

    /// Il catalogo di oggi: quello salvato se ha meno di un giorno, altrimenti
    /// riletto da Kiwix (se Kiwix non risponde resta quello salvato).
    pub async fn fresh(data: &Path, base: &str) -> Result<Catalog> {
        let now = chrono::Utc::now().timestamp();
        let saved = Self::load(data);
        if let Some(c) = saved.as_ref().filter(|c| now - c.fetched_at < 86_400 && !c.entries.is_empty()) {
            return Ok(Catalog { fetched_at: c.fetched_at, entries: c.entries.clone() });
        }
        match fetch(base).await {
            Ok(entries) if !entries.is_empty() => {
                let c = Catalog { fetched_at: now, entries };
                std::fs::create_dir_all(super::dir(data))?;
                std::fs::write(path(data), serde_json::to_string(&c)?)?;
                Ok(c)
            }
            Ok(_) => saved.context("catalogo di Kiwix vuoto"),
            Err(e) => saved.ok_or(e),
        }
    }

    pub fn find(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key() == key)
    }
}

/// Legge dal catalogo OPDS i pacchetti dei progetti importabili.
async fn fetch(base: &str) -> Result<Vec<Entry>> {
    let client = reqwest::Client::builder().user_agent(crate::crawl::user_agent()).timeout(std::time::Duration::from_secs(120)).build()?;
    // Tutto il catalogo in una richiesta (qualche MB), poi i tipi importabili.
    let url = format!("{}/entries?count=20000", base.trim_end_matches('/'));
    let xml = client.get(&url).send().await?.error_for_status()?.text().await?;
    let mut out: Vec<Entry> = parse(&xml).into_iter().filter(|e| PROJECTS.contains(&e.category.as_str())).collect();
    out.sort_by(|a, b| (&a.category, &a.lang, &a.name, &a.flavour).cmp(&(&b.category, &b.lang, &b.name, &b.flavour)));
    Ok(out)
}

/// Le voci di una pagina del catalogo OPDS (Atom).
pub fn parse(xml: &str) -> Vec<Entry> {
    let doc = Html::parse_document(xml);
    let sel = |s: &str| Selector::parse(s).unwrap();
    let (entry, link) = (sel("entry"), sel("link"));
    let text = |e: &scraper::ElementRef, tag: &str| e.select(&sel(tag)).next().map(|x| x.text().collect::<String>().trim().to_string()).unwrap_or_default();
    let mut out = Vec::new();
    for e in doc.select(&entry) {
        let Some(acq) = e.select(&link).find(|l| l.value().attr("type") == Some("application/x-zim")) else { continue };
        let href = acq.value().attr("href").unwrap_or_default();
        out.push(Entry {
            name: text(&e, "name"),
            flavour: text(&e, "flavour"),
            lang: text(&e, "language").split(',').next().unwrap_or_default().to_string(),
            title: text(&e, "title"),
            // La cartella di scaricamento dice il tipo meglio della categoria (spesso assente).
            category: href.split("/zim/").nth(1).and_then(|r| r.split('/').next()).unwrap_or_default().to_string(),
            date: text(&e, "updated").chars().take(10).collect(),
            articles: text(&e, "articlecount").parse().unwrap_or(0),
            size: acq.value().attr("length").and_then(|v| v.parse().ok()).unwrap_or(0),
            url: href.trim_end_matches(".meta4").to_string(),
        });
    }
    out
}

/// Impronta SHA-256 pubblicata nel metalink del file (…zim.meta4).
pub async fn sha256_of(client: &reqwest::Client, url: &str) -> Result<Option<String>> {
    let xml = client.get(format!("{url}.meta4")).send().await?.error_for_status()?.text().await?;
    let doc = Html::parse_document(&xml);
    let hash = Selector::parse("hash").unwrap();
    Ok(doc.select(&hash).find(|h| h.value().attr("type") == Some("sha-256")).map(|h| h.text().collect::<String>().trim().to_lowercase()))
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn voce_del_catalogo() {
        let xml = r#"<feed><entry><title>Wikivoyage</title><updated>2026-09-17T00:00:00Z</updated><language>ita</language>
<name>wikivoyage_it_all</name><flavour>nopic</flavour><category>altro</category><articleCount>16323</articleCount>
<link rel="http://opds-spec.org/acquisition/open-access" type="application/x-zim" href="https://lb.download.kiwix.org/zim/wikivoyage/wikivoyage_it_all_nopic_2026-09.zim.meta4" length="109837312"/></entry></feed>"#;
        let e = &super::parse(xml)[0];
        assert_eq!((e.key().as_str(), e.lang.as_str(), e.articles, e.size), ("wikivoyage_it_all_nopic", "ita", 16323, 109837312));
        assert_eq!(e.url, "https://lb.download.kiwix.org/zim/wikivoyage/wikivoyage_it_all_nopic_2026-09.zim");
        assert_eq!((e.version().as_str(), e.date.as_str(), e.category.as_str()), ("2026-09", "2026-09-17", "wikivoyage"));
    }
}
