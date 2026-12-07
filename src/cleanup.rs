// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Store cleanup: pages that no longer exist, pages and sites that no longer
//! respond. A 404/410 page is removed immediately; one that does not respond
//! only after several failures spaced out in time, so a site that is down for
//! a few hours does not lose its pages.

use crate::store::ST_GONE;
use anyhow::Result;
use rusqlite::{params, OptionalExtension, Transaction};

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Removes a page from the store and records it among the removals.
pub fn remove_page(tx: &Transaction, id: i64, reason: &str) -> Result<()> {
    let row: Option<(String, String)> = tx
        .prepare_cached("SELECT url, host FROM urls WHERE id = ?1")?
        .query_row(params![id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let had_page = tx.prepare_cached("DELETE FROM pages WHERE url_id = ?1")?.execute(params![id])? > 0;
    tx.prepare_cached("DELETE FROM links WHERE src = ?1")?.execute(params![id])?;
    tx.prepare_cached("UPDATE urls SET status = ?1 WHERE id = ?2")?.execute(params![ST_GONE, id])?;
    if let (Some((url, host)), true) = (row, had_page) {
        tx.prepare_cached("INSERT INTO removed(url, host, reason, at) VALUES (?1, ?2, ?3, ?4)")?
            .execute(params![url, host, reason, now()])?;
    }
    Ok(())
}

/// Counts a failure if it is at least `spacing` seconds after the previous one;
/// when the threshold is reached, the page is removed.
pub fn page_failed(tx: &Transaction, id: i64, spacing: i64, threshold: i64) -> Result<()> {
    let t = now();
    tx.prepare_cached(
        "UPDATE pages SET fail_count = fail_count + 1, last_fail = ?1
         WHERE url_id = ?2 AND (last_fail = 0 OR ?1 - last_fail >= ?3)",
    )?
    .execute(params![t, id, spacing])?;
    let fails: Option<i64> =
        tx.prepare_cached("SELECT fail_count FROM pages WHERE url_id = ?1")?.query_row(params![id], |r| r.get(0)).optional()?;
    if fails.unwrap_or(0) >= threshold {
        remove_page(tx, id, &format!("irraggiungibile ({threshold} tentativi)"))?;
    }
    Ok(())
}

/// Like `page_failed`, for a whole site: at the threshold all its pages are removed.
pub fn host_failed(tx: &Transaction, host: &str, spacing: i64, threshold: i64) -> Result<()> {
    let t = now();
    tx.prepare_cached(
        "INSERT INTO host_health(host, fails, first_fail, last_fail) VALUES (?1, 1, ?2, ?2)
         ON CONFLICT(host) DO UPDATE SET fails = fails + 1, last_fail = ?2
         WHERE status = 'osservato' AND ?2 - last_fail >= ?3",
    )?
    .execute(params![host, t, spacing])?;
    let fails: i64 = tx.prepare_cached("SELECT fails FROM host_health WHERE host = ?1")?.query_row(params![host], |r| r.get(0))?;
    if fails >= threshold {
        let ids: Vec<i64> = tx
            .prepare_cached("SELECT p.url_id FROM pages p JOIN urls u ON u.id = p.url_id WHERE u.host = ?1")?
            .query_map(params![host], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for id in ids {
            remove_page(tx, id, "sito irraggiungibile")?;
        }
        tx.prepare_cached("UPDATE host_health SET status = 'rimosso' WHERE host = ?1")?.execute(params![host])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn db() -> Connection {
        let dir = std::env::temp_dir().join(format!("scandaglio-pulizia-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("crawl.db");
        let _ = std::fs::remove_file(&path);
        let c = crate::store::open(&path).unwrap();
        c.execute_batch(
            "INSERT INTO urls(id, url, host, depth, status) VALUES (1, 'https://a.it/', 'a.it', 0, 1), (2, 'https://a.it/b', 'a.it', 1, 1);
             INSERT INTO pages(url_id, final_url, title, description, headings, body, lang, simhash, http_status, fetched_at)
             VALUES (1, 'https://a.it/', 't', '', '', 'x', 'it', 0, 200, 0), (2, 'https://a.it/b', 't', '', '', 'x', 'it', 0, 200, 0);",
        )
        .unwrap();
        c
    }

    #[test]
    fn thresholds_and_spacing() {
        let mut c = db();
        let tx = c.transaction().unwrap();
        // Three failures close together count as one.
        for _ in 0..3 {
            page_failed(&tx, 1, 3600, 3).unwrap();
        }
        let n: i64 = tx.query_row("SELECT count(*) FROM pages WHERE url_id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        // Without minimum spacing, the page is removed the third time.
        for _ in 0..3 {
            page_failed(&tx, 2, 0, 3).unwrap();
        }
        let n: i64 = tx.query_row("SELECT count(*) FROM pages WHERE url_id = 2", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
        let reason: String = tx.query_row("SELECT reason FROM removed", [], |r| r.get(0)).unwrap();
        assert!(reason.starts_with("irraggiungibile"));
        // A site that fails three times loses all its pages.
        for _ in 0..3 {
            host_failed(&tx, "a.it", 0, 3).unwrap();
        }
        let n: i64 = tx.query_row("SELECT count(*) FROM pages", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }
}

/// Removes all pages, links and queue of a site from the store, to download it
/// again from scratch (the removed pages stay recorded among the removals).
/// Returns how many pages were removed.
pub fn forget_host(path: &std::path::Path, host: &str) -> Result<usize> {
    let mut c = crate::store::open(path)?;
    let tx = c.transaction()?;
    let now = chrono::Utc::now().timestamp();
    let ids = "SELECT id FROM urls WHERE host = ?1";
    tx.execute(
        &format!("INSERT INTO removed(url, host, reason, at) SELECT final_url, ?1, 'riscaricato', ?2 FROM pages WHERE url_id IN ({ids})"),
        params![host, now],
    )?;
    let pages = tx.execute(&format!("DELETE FROM pages WHERE url_id IN ({ids})"), params![host])?;
    tx.execute(&format!("DELETE FROM links WHERE src IN ({ids}) OR dst IN ({ids})"), params![host])?;
    tx.execute(&format!("DELETE FROM skips WHERE url_id IN ({ids})"), params![host]).ok();
    tx.execute("DELETE FROM urls WHERE host = ?1", params![host])?;
    tx.execute("DELETE FROM host_health WHERE host = ?1", params![host]).ok();
    tx.commit()?;
    Ok(pages)
}
