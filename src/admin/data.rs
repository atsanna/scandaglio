// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Interrogazioni in sola lettura sull'archivio del crawler (crawl.db).

use crate::store::{ST_DUPLICATE, ST_QUEUED, ST_SKIPPED, ST_STORED};
use anyhow::Result;
use rusqlite::{params, Connection, OpenFlags};
use std::collections::HashMap;
use std::path::Path;

pub fn open_ro(path: &Path) -> Result<Option<Connection>> {
    if !path.exists() {
        return Ok(None);
    }
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)?;
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(Some(c))
}

#[derive(Default, Clone)]
pub struct Counts {
    pub discovered: i64,
    pub queued: i64,
    pub stored: i64,
    pub skipped: i64,
    pub duplicate: i64,
    pub hosts: i64,
    pub links: i64,
    pub dated: i64,
    /// Pagine dei pacchetti offline (Kiwix): fuori da tutti gli altri conteggi, che sono del crawler.
    pub offline: i64,
}

pub fn counts(c: &Connection) -> Result<Counts> {
    let mut out = Counts::default();
    let mut st = c.prepare("SELECT status, count(*) FROM urls WHERE origin IS NULL GROUP BY status")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
    for row in rows {
        let (s, n) = row?;
        out.discovered += n;
        match s {
            ST_QUEUED => out.queued = n,
            ST_STORED => out.stored = n,
            ST_SKIPPED => out.skipped = n,
            ST_DUPLICATE => out.duplicate = n,
            _ => {}
        }
    }
    out.offline = c.query_row("SELECT count(*) FROM urls WHERE origin IS NOT NULL AND status = ?1", [ST_STORED], |r| r.get(0))?;
    out.hosts = c.query_row("SELECT count(DISTINCT host) FROM urls WHERE origin IS NULL", [], |r| r.get(0))?;
    out.links = c.query_row("SELECT count(*) FROM links", [], |r| r.get(0))?;
    out.dated = c.query_row(
        "SELECT count(*) FROM pages p JOIN urls u ON u.id = p.url_id WHERE p.published > 0 AND u.origin IS NULL",
        [],
        |r| r.get(0),
    )?;
    Ok(out)
}

pub struct Run {
    pub started: i64,
    pub ended: Option<i64>,
    pub status: String,
    pub pages_start: i64,
    pub pages_end: i64,
    pub errors: i64,
}

pub fn runs(c: &Connection, limit: usize) -> Result<Vec<Run>> {
    let has: i64 = c.query_row("SELECT count(*) FROM sqlite_master WHERE name = 'runs'", [], |r| r.get(0))?;
    if has == 0 {
        return Ok(vec![]);
    }
    let mut st = c.prepare(
        "SELECT started, ended, status, pages_start, pages_end, errors FROM runs ORDER BY id DESC LIMIT ?1",
    )?;
    let rows = st.query_map(params![limit as i64], |r| {
        Ok(Run {
            started: r.get(0)?,
            ended: r.get(1)?,
            status: r.get(2)?,
            pages_start: r.get(3)?,
            pages_end: r.get(4)?,
            errors: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Pagine archiviate per giorno (data locale), gli ultimi `days` giorni con attività.
pub fn pages_per_day(c: &Connection, days: usize) -> Result<Vec<(String, i64)>> {
    let mut st = c.prepare(
        "SELECT date(p.fetched_at, 'unixepoch', 'localtime') AS d, count(*) FROM pages p JOIN urls u ON u.id = p.url_id
         WHERE u.origin IS NULL GROUP BY d ORDER BY d DESC LIMIT ?1",
    )?;
    let rows = st.query_map(params![days as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let mut v: Vec<(String, i64)> = rows.collect::<Result<_, _>>()?;
    v.reverse();
    Ok(v)
}

#[derive(Clone)]
pub struct SiteRow {
    pub host: String,
    /// Pagine scaricate dal crawler.
    pub pages: i64,
    /// Pagine importate dai pacchetti offline (Kiwix).
    pub offline: i64,
    pub lang: String,
    pub last_fetch: i64,
}

/// Siti con più pagine archiviate (del crawler e dei pacchetti offline, contate a parte), filtrati per parte del nome.
pub fn sites(c: &Connection, filter: &str, limit: usize) -> Result<Vec<SiteRow>> {
    let mut langs: HashMap<String, (String, i64)> = HashMap::new();
    for (host, lang, n) in crate::store::load_lang_stats(c)? {
        let e = langs.entry(host).or_insert((lang.clone(), 0));
        if n > e.1 {
            *e = (lang, n);
        }
    }
    let mut st = c.prepare(
        "SELECT u.host, sum(u.origin IS NULL), sum(u.origin IS NOT NULL),
                coalesce(max(CASE WHEN u.origin IS NULL THEN p.fetched_at END), 0)
         FROM pages p JOIN urls u ON u.id = p.url_id
         WHERE u.host LIKE ?1 GROUP BY u.host ORDER BY count(*) DESC, 1 LIMIT ?2",
    )?;
    let pattern = format!("%{}%", filter.replace(['%', '_'], ""));
    let rows = st.query_map(params![pattern, limit as i64], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (host, pages, offline, last_fetch) = row?;
        let lang = langs.get(&host).map(|(l, _)| l.clone()).unwrap_or_default();
        out.push(SiteRow { host, pages, offline, lang, last_fetch });
    }
    Ok(out)
}

pub struct PageRow {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub lang: String,
    pub published: i64,
    pub fetched_at: i64,
}

pub fn site_pages(c: &Connection, host: &str, limit: usize) -> Result<Vec<PageRow>> {
    let mut st = c.prepare(
        "SELECT p.url_id, p.final_url, p.title, p.lang, p.published, p.fetched_at
         FROM pages p JOIN urls u ON u.id = p.url_id WHERE u.host = ?1 ORDER BY p.fetched_at DESC LIMIT ?2",
    )?;
    let rows = st.query_map(params![host, limit as i64], |r| {
        Ok(PageRow {
            id: r.get(0)?,
            url: r.get(1)?,
            title: r.get(2)?,
            lang: r.get(3)?,
            published: r.get(4)?,
            fetched_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// URL di un sito per stato: (in coda, scartati, duplicati).
pub fn site_status(c: &Connection, host: &str) -> Result<(i64, i64, i64)> {
    let q = |s: i64| -> Result<i64> {
        Ok(c.query_row("SELECT count(*) FROM urls WHERE host = ?1 AND status = ?2", params![host, s], |r| r.get(0))?)
    };
    Ok((q(ST_QUEUED)?, q(ST_SKIPPED)?, q(ST_DUPLICATE)?))
}

/// Stato di un indirizzo nell'archivio del crawler e, se non è stato archiviato,
/// il motivo annotato (codice della tabella skips). None se l'indirizzo non c'è.
pub fn crawl_state(c: &Connection, url: &str) -> Option<(i64, Option<String>)> {
    let u = crate::urlnorm::parse_abs(url)?;
    let has_skips = c.prepare("SELECT 1 FROM skips LIMIT 1").is_ok();
    let sql = if has_skips {
        "SELECT u.status, s.reason FROM urls u LEFT JOIN skips s ON s.url_id = u.id WHERE u.url = ?1"
    } else {
        "SELECT status, NULL FROM urls WHERE url = ?1"
    };
    c.query_row(sql, params![u.as_str()], |r| Ok((r.get(0)?, r.get(1)?))).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pacchetti_offline_contati_a_parte() {
        let dir = std::env::temp_dir().join(format!("scandaglio-data-offline-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("crawl.db");
        let _ = std::fs::remove_file(&path);
        let c = crate::store::open(&path).unwrap();
        c.execute_batch(
            "INSERT INTO urls(id, url, host, depth, status, origin) VALUES
                (1, 'https://it.wikipedia.org/wiki/A', 'it.wikipedia.org', 0, 1, NULL),
                (2, 'https://it.wikipedia.org/wiki/B', 'it.wikipedia.org', 0, 1, 'kiwix:wikipedia_it'),
                (3, 'https://it.wikipedia.org/wiki/C', 'it.wikipedia.org', 0, 1, 'kiwix:wikipedia_it'),
                (4, 'https://askubuntu.com/questions/1', 'askubuntu.com', 0, 1, 'kiwix:askubuntu'),
                (5, 'https://a.it/', 'a.it', 0, 0, NULL);
             INSERT INTO pages(url_id, final_url, title, description, headings, body, lang, simhash, http_status, fetched_at, published) VALUES
                (1, 'https://it.wikipedia.org/wiki/A', 't', '', '', 'x', 'it', 0, 200, 100, 5),
                (2, 'https://it.wikipedia.org/wiki/B', 't', '', '', 'x', 'it', 0, 200, 200, 5),
                (3, 'https://it.wikipedia.org/wiki/C', 't', '', '', 'x', 'it', 0, 200, 200, 0),
                (4, 'https://askubuntu.com/questions/1', 't', '', '', 'x', 'en', 0, 200, 200, 0);",
        )
        .unwrap();
        let n = counts(&c).unwrap();
        assert_eq!((n.discovered, n.stored, n.queued, n.offline, n.hosts, n.dated), (2, 1, 1, 3, 2, 1));
        let s = sites(&c, "", 10).unwrap();
        let w = s.iter().find(|r| r.host == "it.wikipedia.org").unwrap();
        assert_eq!((w.pages, w.offline, w.last_fetch), (1, 2, 100));
        let a = s.iter().find(|r| r.host == "askubuntu.com").unwrap();
        assert_eq!((a.pages, a.offline, a.last_fetch), (0, 1, 0));
        assert_eq!(pages_per_day(&c, 14).unwrap().iter().map(|(_, n)| n).sum::<i64>(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
