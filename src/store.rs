// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Archivio SQLite del crawler: URL scoperti, pagine scaricate e link fra pagine.
//! Le scritture passano da un unico thread, a transazioni raggruppate.

use anyhow::Result;
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Stati di un URL nella tabella `urls`.
pub const ST_QUEUED: i64 = 0;
pub const ST_STORED: i64 = 1;
pub const ST_SKIPPED: i64 = 2;
pub const ST_DUPLICATE: i64 = 3;
/// Pagina tolta dalla pulizia (sparita, irraggiungibile, vietata).
pub const ST_GONE: i64 = 4;

pub struct PageRec {
    pub final_url: String,
    pub title: String,
    pub description: String,
    pub headings: String,
    pub body: String,
    pub lang: String,
    pub simhash: u64,
    pub http_status: u16,
    pub published: Option<i64>,
    /// Dati strutturati (JSON), immagini (JSON) e immagine di anteprima; vuoti se assenti.
    pub rich: String,
    pub images: String,
    pub og_image: String,
    pub filetype: String,
    /// Tracker di terze parti: quanti siti distinti (trackers::UNKNOWN se non si
    /// sa) e quali, separati da spazi.
    pub trackers: i64,
    pub tracker_hosts: String,
}

pub enum DbMsg {
    Url { id: i64, url: String, host: String, depth: u32 },
    Done { id: i64, status: i64, page: Option<PageRec>, links: Vec<(i64, String)> },
    /// Avanzamento o chiusura di un'esecuzione del crawler.
    Run { id: i64, pages: i64, errors: i64, ended: bool, status: String },
    /// Feed RSS o Atom trovato in una pagina.
    Feed { url: String, host: String },
    /// Feed letto durante un aggiornamento.
    FeedChecked { url: String },
    /// Ricontrollo: la pagina non è cambiata.
    Touch { id: i64 },
    /// Ricontrollo: la pagina non esiste più (o non va più indicizzata).
    Gone { id: i64, reason: String },
    /// Ricontrollo fallito: dopo `threshold` fallimenti distanziati di `spacing` secondi la pagina si toglie.
    PageFail { id: i64, spacing: i64, threshold: i64 },
    /// Sito irraggiungibile: dopo `threshold` fallimenti distanziati si tolgono tutte le sue pagine.
    HostFail { host: String, spacing: i64, threshold: i64 },
    /// Sito di nuovo raggiungibile.
    HostOk { host: String },
    /// Perché un indirizzo non è stato archiviato (codice[:dettaglio], vedi crawl::reasons).
    Reason { id: i64, reason: String },
    /// Rinnovo di un sito pieno: archiviata la pagina `id` (data `date`), se il
    /// sito supera `cap` pagine si toglie la sua pagina datata più vecchia.
    Renew { id: i64, host: String, date: i64, cap: usize },
}

/// Testo compresso con zstd, per l'archivio.
pub fn pack(text: &str) -> Vec<u8> {
    zstd::encode_all(text.as_bytes(), 9).unwrap_or_else(|_| text.as_bytes().to_vec())
}

/// Testo di una pagina dall'archivio: compresso (body_z) o, negli archivi vecchi, in chiaro.
pub fn unpack(plain: String, packed: Option<Vec<u8>>) -> String {
    match packed {
        Some(z) if !z.is_empty() => zstd::decode_all(&z[..]).ok().and_then(|b| String::from_utf8(b).ok()).unwrap_or(plain),
        _ => plain,
    }
}

/// Comprime il testo delle pagine archiviate in chiaro, sfoltisce la frontiera
/// (al più `keep_queued` indirizzi in coda per sito, i più vicini ai semi) e
/// recupera lo spazio (VACUUM). Restituisce (pagine compresse, indirizzi tolti).
pub fn compact(path: &Path, keep_queued: usize, max_frontier: usize) -> Result<(usize, usize)> {
    let mut c = open(path)?;
    let tx = c.transaction()?;
    let rows: Vec<(i64, String)> = tx
        .prepare("SELECT url_id, body FROM pages WHERE body <> ''")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (id, body) in &rows {
        tx.execute("UPDATE pages SET body_z = ?1, body = '' WHERE url_id = ?2", params![pack(body), id])?;
    }
    let trimmed = tx.execute(
        "DELETE FROM urls WHERE id IN (
             SELECT id FROM (SELECT id, ROW_NUMBER() OVER (PARTITION BY host ORDER BY depth, id) AS rn
                             FROM urls WHERE status = 0)
             WHERE rn > ?1)",
        params![keep_queued as i64],
    )? + tx.execute(
        "DELETE FROM urls WHERE id IN (
             SELECT id FROM urls WHERE status = 0 ORDER BY depth, id LIMIT -1 OFFSET ?1)",
        params![max_frontier as i64],
    )?;
    tx.execute("DELETE FROM skips WHERE url_id NOT IN (SELECT id FROM urls)", []).ok();
    tx.execute("DELETE FROM links WHERE dst NOT IN (SELECT id FROM urls)", [])?;
    tx.commit()?;
    c.execute_batch("VACUUM;")?;
    Ok((rows.len(), trimmed))
}

pub fn open(path: &Path) -> Result<Connection> {
    let c = Connection::open(path)?;
    // Un altro processo (crawl, indice, import) può scrivere nello stesso momento.
    c.busy_timeout(std::time::Duration::from_secs(60))?;
    c.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         CREATE TABLE IF NOT EXISTS urls(
             id INTEGER PRIMARY KEY,
             url TEXT UNIQUE NOT NULL,
             host TEXT NOT NULL,
             depth INTEGER NOT NULL,
             status INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS pages(
             url_id INTEGER PRIMARY KEY,
             final_url TEXT NOT NULL,
             title TEXT NOT NULL,
             description TEXT NOT NULL,
             headings TEXT NOT NULL,
             body TEXT NOT NULL,
             lang TEXT NOT NULL,
             simhash INTEGER NOT NULL,
             http_status INTEGER NOT NULL,
             fetched_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS links(
             src INTEGER NOT NULL,
             dst INTEGER NOT NULL,
             anchor TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS links_src ON links(src);
         CREATE INDEX IF NOT EXISTS links_dst ON links(dst);
         CREATE TABLE IF NOT EXISTS runs(
             id INTEGER PRIMARY KEY,
             started INTEGER NOT NULL,
             ended INTEGER,
             status TEXT NOT NULL,
             pages_start INTEGER NOT NULL,
             pages_end INTEGER NOT NULL,
             errors INTEGER NOT NULL);",
    )?;
    // Migrazione: colonne aggiunte dopo la prima versione dell'archivio.
    for (col, decl) in [
        ("published", "INTEGER NOT NULL DEFAULT 0"),
        ("rich", "TEXT NOT NULL DEFAULT ''"),
        ("images", "TEXT NOT NULL DEFAULT ''"),
        ("og_image", "TEXT NOT NULL DEFAULT ''"),
        ("filetype", "TEXT NOT NULL DEFAULT 'html'"),
        ("fail_count", "INTEGER NOT NULL DEFAULT 0"),
        ("last_fail", "INTEGER NOT NULL DEFAULT 0"),
        ("body_z", "BLOB"),
        // Con un valore predefinito costante SQLite aggiunge la colonna senza
        // riscrivere la tabella: istantaneo anche con un milione di pagine.
        ("trackers", "INTEGER NOT NULL DEFAULT -1"),
        ("tracker_hosts", "TEXT NOT NULL DEFAULT ''"),
    ] {
        let has: bool = c.prepare(&format!("SELECT 1 FROM pragma_table_info('pages') WHERE name = '{col}'"))?.exists([])?;
        if !has {
            c.execute_batch(&format!("ALTER TABLE pages ADD COLUMN {col} {decl};"))?;
        }
    }
    // Origine degli indirizzi entrati da un pacchetto Kiwix ("kiwix:<pacchetto>"):
    // stanno nell'archivio e nell'indice, ma non contano nei limiti del crawler e
    // non si ricontrollano sul sito (si aggiornano col pacchetto nuovo).
    let has_origin: bool = c.prepare("SELECT 1 FROM pragma_table_info('urls') WHERE name = 'origin'")?.exists([])?;
    if !has_origin {
        c.execute_batch("ALTER TABLE urls ADD COLUMN origin TEXT;")?;
    }
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS removed(
             url TEXT NOT NULL, host TEXT NOT NULL, reason TEXT NOT NULL, at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS host_health(
             host TEXT PRIMARY KEY, fails INTEGER NOT NULL, first_fail INTEGER NOT NULL,
             last_fail INTEGER NOT NULL, status TEXT NOT NULL DEFAULT 'osservato');",
    )?;
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS feeds(
             url TEXT PRIMARY KEY, host TEXT NOT NULL, found INTEGER NOT NULL, checked INTEGER NOT NULL DEFAULT 0);",
    )?;
    // Indici per i conteggi dell'amministrazione: senza, con un milione di pagine
    // ogni conteggio scorre gigabyte di testo. La prima volta richiedono qualche secondo.
    c.execute_batch(
        "CREATE INDEX IF NOT EXISTS urls_status ON urls(status);
         CREATE INDEX IF NOT EXISTS urls_host ON urls(host, status);
         CREATE INDEX IF NOT EXISTS pages_published ON pages(published) WHERE published > 0;
         CREATE INDEX IF NOT EXISTS pages_fetched ON pages(fetched_at);
         CREATE INDEX IF NOT EXISTS pages_lang ON pages(url_id, lang, fetched_at);
         CREATE TABLE IF NOT EXISTS skips(url_id INTEGER PRIMARY KEY, reason TEXT NOT NULL, at INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS pages_failing ON pages(fail_count) WHERE fail_count > 0;
         CREATE INDEX IF NOT EXISTS pages_trackers ON pages(trackers, tracker_hosts) WHERE trackers >= 0;
         CREATE INDEX IF NOT EXISTS urls_origin ON urls(origin) WHERE origin IS NOT NULL;",
    )?;
    Ok(c)
}

pub struct UrlRow {
    pub id: i64,
    pub url: String,
    pub depth: u32,
    pub status: i64,
    /// Entrato da un pacchetto Kiwix: noto al crawler, ma fuori dai suoi conti.
    pub external: bool,
}

/// Stato salvato, per riprendere un crawl interrotto.
pub fn load_state(c: &Connection) -> Result<(Vec<UrlRow>, usize)> {
    let mut st = c.prepare("SELECT id, url, depth, status, origin IS NOT NULL FROM urls ORDER BY id")?;
    let rows = st
        .query_map([], |r| {
            Ok(UrlRow { id: r.get(0)?, url: r.get(1)?, depth: r.get(2)?, status: r.get(3)?, external: r.get(4)? })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    // Le pagine dei pacchetti Kiwix non contano nel limite di pagine.
    let all: i64 = c.query_row("SELECT count(*) FROM pages", [], |r| r.get(0))?;
    let external: i64 = c.query_row("SELECT count(*) FROM urls WHERE origin IS NOT NULL AND status = ?1", [ST_STORED], |r| r.get(0))?;
    let stored = all - external;
    Ok((rows, stored as usize))
}

/// Pagine archiviate per sito e lingua, per riprendere le quote per lingua.
pub fn load_lang_stats(c: &Connection) -> Result<Vec<(String, String, i64)>> {
    let mut st = c.prepare(
        "SELECT u.host, p.lang, count(*) FROM pages p JOIN urls u ON u.id = p.url_id WHERE u.origin IS NULL GROUP BY u.host, p.lang",
    )?;
    let rows = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn spawn_writer(path: PathBuf) -> Result<(Sender<DbMsg>, JoinHandle<Result<()>>)> {
    let mut conn = open(&path)?;
    let (tx, rx) = mpsc::channel::<DbMsg>();
    let h = std::thread::spawn(move || writer_loop(&mut conn, rx));
    Ok((tx, h))
}

fn writer_loop(conn: &mut Connection, rx: Receiver<DbMsg>) -> Result<()> {
    loop {
        let first = match rx.recv() {
            Ok(m) => m,
            Err(_) => return Ok(()),
        };
        let tx = conn.transaction()?;
        apply(&tx, first)?;
        let deadline = Instant::now() + Duration::from_secs(1);
        let mut closed = false;
        for _ in 0..5000 {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(m) => apply(&tx, m)?,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    closed = true;
                    break;
                }
            }
        }
        tx.commit()?;
        if closed {
            return Ok(());
        }
    }
}

fn apply(tx: &rusqlite::Transaction, m: DbMsg) -> Result<()> {
    match m {
        DbMsg::FeedChecked { url } => {
            tx.prepare_cached("UPDATE feeds SET checked = ?1 WHERE url = ?2")?
                .execute(params![chrono::Utc::now().timestamp(), url])?;
        }
        DbMsg::Touch { id } => {
            tx.prepare_cached("UPDATE pages SET fetched_at = ?1, fail_count = 0, last_fail = 0 WHERE url_id = ?2")?
                .execute(params![chrono::Utc::now().timestamp(), id])?;
        }
        DbMsg::Gone { id, reason } => crate::cleanup::remove_page(tx, id, &reason)?,
        DbMsg::Renew { id, host, date, cap } => {
            crate::crawl::renew::evict(tx, id, &host, date, cap)?;
        }
        DbMsg::PageFail { id, spacing, threshold } => crate::cleanup::page_failed(tx, id, spacing, threshold)?,
        DbMsg::HostFail { host, spacing, threshold } => crate::cleanup::host_failed(tx, &host, spacing, threshold)?,
        DbMsg::HostOk { host } => {
            tx.prepare_cached("DELETE FROM host_health WHERE host = ?1 AND status = 'osservato'")?.execute(params![host])?;
        }
        DbMsg::Feed { url, host } => {
            tx.prepare_cached("INSERT OR IGNORE INTO feeds(url, host, found) VALUES (?1, ?2, ?3)")?
                .execute(params![url, host, chrono::Utc::now().timestamp()])?;
        }
        DbMsg::Run { id, pages, errors, ended, status } => {
            let ended = ended.then(|| chrono::Utc::now().timestamp());
            tx.prepare_cached("UPDATE runs SET pages_end = ?1, errors = ?2, status = ?3, ended = ?4 WHERE id = ?5")?
                .execute(params![pages, errors, status, ended, id])?;
        }
        DbMsg::Url { id, url, host, depth } => {
            tx.prepare_cached(
                "INSERT OR IGNORE INTO urls(id, url, host, depth, status) VALUES (?1, ?2, ?3, ?4, 0)",
            )?
            .execute(params![id, url, host, depth])?;
        }
        DbMsg::Reason { id, reason } => {
            tx.prepare_cached("INSERT OR REPLACE INTO skips(url_id, reason, at) VALUES (?1, ?2, strftime('%s','now'))")?
                .execute(params![id, reason])?;
        }
        DbMsg::Done { id, status, page, links } => {
            tx.prepare_cached("UPDATE urls SET status = ?1 WHERE id = ?2")?
                .execute(params![status, id])?;
            if status == ST_STORED {
                tx.prepare_cached("DELETE FROM skips WHERE url_id = ?1")?.execute(params![id])?;
            }
            if let Some(p) = page {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                tx.prepare_cached(
                    "INSERT OR REPLACE INTO pages(url_id, final_url, title, description, headings,
                         body, lang, simhash, http_status, fetched_at, published, rich, images, og_image, filetype, body_z,
                         trackers, tracker_hosts)
                     VALUES (?1, ?2, ?3, ?4, ?5, '', ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?6, ?16, ?17)",
                )?
                .execute(params![
                    id,
                    p.final_url,
                    p.title,
                    p.description,
                    p.headings,
                    pack(&p.body),
                    p.lang,
                    p.simhash as i64,
                    p.http_status,
                    now,
                    p.published.unwrap_or(0),
                    p.rich,
                    p.images,
                    p.og_image,
                    p.filetype,
                    p.trackers,
                    p.tracker_hosts
                ])?;
            }
            tx.prepare_cached("DELETE FROM links WHERE src = ?1")?.execute(params![id])?;
            let mut ins = tx.prepare_cached("INSERT INTO links(src, dst, anchor) VALUES (?1, ?2, ?3)")?;
            for (dst, anchor) in links {
                ins.execute(params![id, dst, anchor])?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un archivio di una versione precedente (senza le colonne dei tracker)
    /// si aggiorna all'apertura: le pagine che c'erano restano «non si sa».
    #[test]
    fn migrazione_delle_colonne_dei_tracker() {
        let dir = std::env::temp_dir().join(format!("scandaglio-migrazione-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("crawl.db");
        let _ = std::fs::remove_file(&path);
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE pages(url_id INTEGER PRIMARY KEY, final_url TEXT NOT NULL, title TEXT NOT NULL,
                     description TEXT NOT NULL, headings TEXT NOT NULL, body TEXT NOT NULL, lang TEXT NOT NULL,
                     simhash INTEGER NOT NULL, http_status INTEGER NOT NULL, fetched_at INTEGER NOT NULL);
                 INSERT INTO pages VALUES (1, 'https://a.it/', 't', '', '', 'testo', 'it', 0, 200, 0);",
            )
            .unwrap();
        }
        let c = open(&path).unwrap();
        let (n, hosts): (i64, String) =
            c.query_row("SELECT trackers, tracker_hosts FROM pages WHERE url_id = 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((n, hosts.as_str()), (crate::trackers::UNKNOWN, ""));
        let has_index: bool = c.prepare("SELECT 1 FROM sqlite_master WHERE name = 'pages_trackers'").unwrap().exists([]).unwrap();
        assert!(has_index);
        // Una seconda apertura non rifà nulla e non sbaglia.
        drop(c);
        open(&path).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
