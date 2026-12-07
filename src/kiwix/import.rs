// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Import di un file ZIM: ogni voce diventa una pagina dell'archivio con il suo
//! indirizzo vero, l'origine del pacchetto e il testo letto dallo stesso parser
//! delle pagine scaricate. L'indirizzo dipende dallo strumento che ha fatto il
//! file (metadato «Scraper»): mwoffliner (Wikimedia), sotoki (Stack Exchange),
//! devdocs2zim (DevDocs), warc2zim/zimit (siti archiviati).

use crate::store::{self, pack, ST_STORED};
use anyhow::{bail, Context, Result};
use rayon::prelude::*;
use rusqlite::{params, Connection};
use std::path::Path;
use tracing::info;

/// Voci lette e analizzate insieme (in parallelo), poi scritte in una transazione.
const BATCH: usize = 2000;

struct Page {
    url: String,
    host: String,
    title: String,
    description: String,
    headings: String,
    body: String,
    lang: String,
    published: Option<i64>,
    /// Immagini della voce (JSON come per le pagine scaricate), con indirizzi
    /// locali /offline/<pacchetto>/… perché stanno nel file ZIM.
    images: String,
}

/// Come passare dal percorso di una voce nel file all'indirizzo vero, e ritorno
/// (per «Leggi offline»): indirizzo = `url_prefix` + (percorso senza `zim_prefix`).
#[derive(Clone, Debug, PartialEq)]
pub struct Mapping {
    pub url_prefix: String,
    pub zim_prefix: String,
    /// Solo le voci il cui percorso comincia così (Stack Exchange: le domande).
    only: &'static str,
}

impl Mapping {
    fn url(&self, path: &str) -> Option<String> {
        if !path.starts_with(self.only) {
            return None;
        }
        Some(match path.strip_prefix(&self.zim_prefix) {
            Some(rest) => format!("{}{rest}", self.url_prefix),
            // Siti archiviati: pagine di altri domini raccolte nello stesso file.
            None if !self.zim_prefix.is_empty() => format!("https://{path}"),
            None => return None,
        })
    }
}

/// La regola degli indirizzi dai metadati del file (None: formato non gestito).
pub fn mapping(scraper: &str, source: &str, name: &str) -> Option<Mapping> {
    let s = scraper.to_lowercase();
    if s.starts_with("mwoffliner") {
        // Progetti Wikimedia: https://it.wikipedia.org/wiki/<voce>.
        (!source.is_empty() && !source.contains('/')).then(|| Mapping { url_prefix: format!("https://{source}/wiki/"), zim_prefix: String::new(), only: "" })
    } else if s.starts_with("sotoki") {
        // Stack Exchange: il sito è l'inizio del nome (stackoverflow.com_en_all); solo le domande.
        let site = name.split('_').next().filter(|d| d.contains('.'))?;
        Some(Mapping { url_prefix: format!("https://{site}/"), zim_prefix: String::new(), only: "questions/" })
    } else if s.starts_with("devdocs2zim") {
        // DevDocs: devdocs_en_<documentazione> → https://devdocs.io/<documentazione>/<pagina>.
        let slug = name.strip_prefix("devdocs_")?.split_once('_')?.1;
        Some(Mapping { url_prefix: format!("https://devdocs.io/{slug}/"), zim_prefix: String::new(), only: "" })
    } else if s.contains("warc2zim") || s.contains("zimit") {
        // Siti archiviati: il percorso comincia col dominio (permacomputing.net/pagina/).
        let site = name.split('_').next().filter(|d| d.contains('.'))?;
        Some(Mapping { url_prefix: format!("https://{site}/"), zim_prefix: format!("{site}/"), only: "" })
    } else {
        None
    }
}

fn meta(z: &zim::Zim, key: &str) -> String {
    z.metadata(key).ok().flatten().and_then(|c| c.to_vec().ok()).map(|v| String::from_utf8_lossy(&v).trim().to_string()).unwrap_or_default()
}

/// Indici delle voci con contenuto (niente rinvii né risorse), in ordine di titolo.
fn articles(z: &zim::Zim) -> Result<Vec<u32>> {
    if let Some(list) = z.article_list_by_title()? {
        return Ok(list.to_vec()?);
    }
    // File più vecchi del formato 6.1: le pagine HTML del namespace dei contenuti.
    let mut out = Vec::new();
    for (i, e) in z.iterate_by_urls().enumerate() {
        if let Ok(e) = e {
            if matches!(e.target, Some(zim::Target::Cluster(..))) && matches!(&e.mime_type, zim::MimeType::Type(t) if t == "text/html") {
                out.push(i as u32);
            }
        }
    }
    Ok(out)
}

/// Importa il file; restituisce le pagine del pacchetto nell'archivio e la regola degli indirizzi.
pub fn import(db: &Path, file: &Path, origin: &str, min_chars: usize) -> Result<(usize, Mapping)> {
    let z = zim::Zim::new(file).with_context(|| format!("apertura di {}", file.display()))?;
    let (scraper, source, name) = (meta(&z, "Scraper"), meta(&z, "Source"), meta(&z, "Name"));
    let Some(map) = mapping(&scraper, &source, &name) else {
        bail!("{}: formato non gestito (Scraper «{scraper}», Source «{source}», Name «{name}»)", file.display());
    };
    let ids = articles(&z)?;
    info!("kiwix: {} voci da {} ({})", ids.len(), file.display(), map.url_prefix);
    let package = origin.strip_prefix("kiwix:").unwrap_or(origin).to_string();
    let start = chrono::Utc::now().timestamp();
    let mut conn = store::open(db)?;
    let (mut done, mut stored, mut short, mut other) = (0usize, 0usize, 0usize, 0usize);
    for chunk in ids.chunks(BATCH) {
        // Lettura in fila (il file si decomprime a blocchi), analisi in parallelo.
        let mut raw = Vec::with_capacity(chunk.len());
        for &i in chunk {
            let Ok(e) = z.get_by_url_index(i) else { continue };
            if !matches!(e.target, Some(zim::Target::Cluster(..))) {
                continue;
            }
            if let Ok(Some(c)) = z.entry_content(&e) {
                if let Ok(bytes) = c.to_vec() {
                    raw.push((e.url, bytes));
                }
            }
        }
        // Err(true): troppo corta; Err(false): fuori dalla regola (pagine di utenti, tag…).
        let pages: Vec<Result<Page, bool>> = raw
            .par_iter()
            .map(|(path, bytes)| {
                let u = map.url(path).and_then(|u| crate::urlnorm::parse_abs(&u)).ok_or(false)?;
                let p = crate::parse::parse(&String::from_utf8_lossy(bytes), &u);
                if p.body.chars().count() < min_chars {
                    return Err(true);
                }
                // Le immagini dentro il file: dall'indirizzo «vero» (che non esiste) a quello locale.
                let images: Vec<crate::parse::Image> = p
                    .images
                    .iter()
                    .filter_map(|i| {
                        let rest = i.url.strip_prefix(&map.url_prefix)?;
                        Some(crate::parse::Image { url: format!("/offline/{package}/{}{rest}", map.zim_prefix), ..i.clone() })
                    })
                    .collect();
                Ok(Page {
                    host: crate::urlnorm::host_key(&u),
                    url: u.to_string(),
                    title: p.title,
                    // Senza descrizione (Wikimedia, Stack Exchange…): l'inizio del testo.
                    description: if p.description.is_empty() { p.body.chars().take(240).collect() } else { p.description },
                    headings: p.headings,
                    body: p.body,
                    lang: p.lang,
                    published: p.published,
                    images: if images.is_empty() { String::new() } else { serde_json::to_string(&images).unwrap_or_default() },
                })
            })
            .collect();
        short += pages.iter().filter(|p| matches!(p, Err(true))).count();
        other += pages.iter().filter(|p| matches!(p, Err(false))).count();
        stored += write(&mut conn, pages.into_iter().flatten(), origin, start)?;
        done += chunk.len();
        if done % (BATCH * 25) < BATCH || done == ids.len() {
            info!("kiwix: {done}/{} voci lette, {stored} pagine, {short} troppo corte, {other} escluse", ids.len());
        }
    }
    // Voci che nella versione nuova non ci sono più.
    let old = remove_where(&mut conn, origin, Some(start))?;
    if old > 0 {
        info!("kiwix: {old} pagine non più nel pacchetto, tolte");
    }
    Ok((count(&conn, origin)?, map))
}

/// Scrive le pagine (indirizzo con l'origine del pacchetto, pagina archiviata).
fn write(conn: &mut Connection, pages: impl Iterator<Item = Page>, origin: &str, at: i64) -> Result<usize> {
    let tx = conn.transaction()?;
    let mut n = 0;
    {
        let mut url = tx.prepare_cached(
            "INSERT INTO urls(url, host, depth, status, origin) VALUES (?1, ?2, 0, ?3, ?4)
             ON CONFLICT(url) DO UPDATE SET status = excluded.status, origin = excluded.origin RETURNING id",
        )?;
        let mut page = tx.prepare_cached(
            "INSERT OR REPLACE INTO pages(url_id, final_url, title, description, headings, body, lang, simhash, http_status,
                 fetched_at, published, rich, images, og_image, filetype, body_z, trackers, tracker_hosts)
             VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, ?7, 200, ?8, ?9, '', ?11, '', 'html', ?10, 0, '')",
        )?;
        for p in pages {
            let id: i64 = url.query_row(params![p.url, p.host, ST_STORED, origin], |r| r.get(0))?;
            page.execute(params![
                id,
                p.url,
                p.title.chars().take(200).collect::<String>(),
                p.description,
                p.headings,
                p.lang,
                crate::text::simhash(&p.body) as i64,
                at,
                p.published.unwrap_or(0),
                pack(&p.body),
                p.images,
            ])?;
            n += 1;
        }
    }
    tx.commit()?;
    Ok(n)
}

fn count(conn: &Connection, origin: &str) -> Result<usize> {
    Ok(conn.query_row("SELECT count(*) FROM urls WHERE origin = ?1", [origin], |r| r.get::<_, i64>(0))? as usize)
}

/// Toglie le pagine di un pacchetto (tutte, o quelle non riscritte da `before`).
fn remove_where(conn: &mut Connection, origin: &str, before: Option<i64>) -> Result<usize> {
    let tx = conn.transaction()?;
    let ids: Vec<i64> = {
        let mut st = tx.prepare(
            "SELECT u.id FROM urls u LEFT JOIN pages p ON p.url_id = u.id
             WHERE u.origin = ?1 AND (?2 IS NULL OR p.fetched_at IS NULL OR p.fetched_at < ?2)",
        )?;
        let rows = st.query_map(params![origin, before], |r| r.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    for id in &ids {
        tx.execute("DELETE FROM pages WHERE url_id = ?1", [id])?;
        tx.execute("DELETE FROM urls WHERE id = ?1", [id])?;
    }
    tx.commit()?;
    Ok(ids.len())
}

/// Toglie dall'archivio tutte le pagine di un pacchetto non più scelto.
pub fn remove(db: &Path, origin: &str) -> Result<usize> {
    let mut conn = store::open(db)?;
    remove_where(&mut conn, origin, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indirizzi_per_formato() {
        let wiki = mapping("mwoffliner 2.0.0", "it.wikivoyage.org", "wikivoyage_it_all").unwrap();
        assert_eq!(wiki.url("Napoli").as_deref(), Some("https://it.wikivoyage.org/wiki/Napoli"));
        let se = mapping("sotoki v3.1.1", "", "communitybuilding.stackexchange.com_en_all").unwrap();
        assert_eq!(se.url("questions/96/how-can-i").as_deref(), Some("https://communitybuilding.stackexchange.com/questions/96/how-can-i"));
        assert_eq!(se.url("users/29/oded"), None);
        let dd = mapping("devdocs2zim v0.2.1", "", "devdocs_en_werkzeug").unwrap();
        assert_eq!(dd.url("deployment/nginx/index").as_deref(), Some("https://devdocs.io/werkzeug/deployment/nginx/index"));
        let zt = mapping("warc2zim 2.3.1,Browsertrix-Crawler 1.14.1,zimit 3.1.3", "", "permacomputing.net_en_all").unwrap();
        assert_eq!(zt.url("permacomputing.net/emulation/").as_deref(), Some("https://permacomputing.net/emulation/"));
        assert_eq!(zt.url("other.org/x").as_deref(), Some("https://other.org/x"));
        assert!(mapping("papers2zim-1.2.0", "", "gutenberg_ar_all").is_none());
    }

    /// Le pagine di un pacchetto entrano con l'origine, non contano per il
    /// crawler e si tolgono quando il pacchetto non serve più.
    #[test]
    fn pagine_di_un_pacchetto() {
        let dir = std::env::temp_dir().join(format!("scandaglio-kiwix-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("crawl.db");
        let mut c = store::open(&db).unwrap();
        // Una voce già trovata dal crawler: diventa del pacchetto, senza doppioni.
        c.execute("INSERT INTO urls(id, url, host, depth, status) VALUES (1, 'https://it.wikivoyage.org/wiki/Roma', 'it.wikivoyage.org', 2, 0)", []).unwrap();
        let page = |u: &str| Page { url: u.into(), host: "it.wikivoyage.org".into(), title: "T".into(), description: String::new(), headings: String::new(), body: "testo ".repeat(50), lang: "it".into(), published: None, images: String::new() };
        let n = write(&mut c, [page("https://it.wikivoyage.org/wiki/Roma"), page("https://it.wikivoyage.org/wiki/Napoli")].into_iter(), "kiwix:prova", 10).unwrap();
        assert_eq!(n, 2);
        assert_eq!(count(&c, "kiwix:prova").unwrap(), 2);
        let (rows, stored) = store::load_state(&c).unwrap();
        assert_eq!(stored, 0, "le pagine del pacchetto non contano nel limite");
        assert!(rows.iter().all(|r| r.external));
        // Versione nuova senza Napoli: Napoli esce.
        write(&mut c, [page("https://it.wikivoyage.org/wiki/Roma")].into_iter(), "kiwix:prova", 20).unwrap();
        assert_eq!(remove_where(&mut c, "kiwix:prova", Some(20)).unwrap(), 1);
        drop(c);
        assert_eq!(remove(&db, "kiwix:prova").unwrap(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
