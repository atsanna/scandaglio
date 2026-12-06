//! Import di un file ZIM fatto con mwoffliner (progetti Wikimedia): ogni voce
//! diventa una pagina dell'archivio con il suo indirizzo vero, l'origine del
//! pacchetto e il testo letto dallo stesso parser delle pagine scaricate.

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

/// Importa il file; restituisce le pagine del pacchetto nell'archivio e il sito delle voci.
pub fn import(db: &Path, file: &Path, origin: &str, min_chars: usize) -> Result<(usize, String)> {
    let z = zim::Zim::new(file).with_context(|| format!("apertura di {}", file.display()))?;
    let scraper = meta(&z, "Scraper");
    let source = meta(&z, "Source");
    if !scraper.starts_with("mwoffliner") || source.is_empty() || source.contains('/') {
        bail!("{}: non è un progetto Wikimedia fatto con mwoffliner (Scraper «{scraper}», Source «{source}»)", file.display());
    }
    let base = format!("https://{source}/wiki/");
    let ids = articles(&z)?;
    info!("kiwix: {} voci da {} ({})", ids.len(), file.display(), source);
    let start = chrono::Utc::now().timestamp();
    let mut conn = store::open(db)?;
    let (mut done, mut stored, mut short) = (0usize, 0usize, 0usize);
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
        let pages: Vec<Option<Page>> = raw
            .par_iter()
            .map(|(path, bytes)| {
                let u = crate::urlnorm::parse_abs(&format!("{base}{path}"))?;
                let p = crate::parse::parse(&String::from_utf8_lossy(bytes), &u);
                if p.body.chars().count() < min_chars {
                    return None;
                }
                Some(Page {
                    host: crate::urlnorm::host_key(&u),
                    url: u.to_string(),
                    title: p.title,
                    // Le pagine di Wikimedia non hanno la descrizione: l'inizio del testo.
                    description: if p.description.is_empty() { p.body.chars().take(240).collect() } else { p.description },
                    headings: p.headings,
                    body: p.body,
                    lang: p.lang,
                    published: p.published,
                })
            })
            .collect();
        short += pages.iter().filter(|p| p.is_none()).count();
        stored += write(&mut conn, pages.into_iter().flatten(), origin, start)?;
        done += chunk.len();
        if done % (BATCH * 25) < BATCH || done == ids.len() {
            info!("kiwix: {done}/{} voci lette, {stored} pagine, {short} troppo corte", ids.len());
        }
    }
    // Voci che nella versione nuova non ci sono più.
    let old = remove_where(&mut conn, origin, Some(start))?;
    if old > 0 {
        info!("kiwix: {old} pagine non più nel pacchetto, tolte");
    }
    Ok((count(&conn, origin)?, source))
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
             VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, ?7, 200, ?8, ?9, '', '', '', 'html', ?10, 0, '')",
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
        let page = |u: &str| Page { url: u.into(), host: "it.wikivoyage.org".into(), title: "T".into(), description: String::new(), headings: String::new(), body: "testo ".repeat(50), lang: "it".into(), published: None };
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
