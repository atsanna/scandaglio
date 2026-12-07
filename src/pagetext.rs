// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Page text read from the crawler store (crawl.db). The index searches the
//! text and the headings but does not store them: snippets, featured answers,
//! reranker, cached copy, AI overview sources, the MCP get_page and vectors read
//! them from here, a few pages at a time and with a single query. Indexes built
//! earlier still store the text: there it is read from the index as before
//! (see `text_stored`).

use anyhow::Result;
use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tantivy::schema::Schema;

/// Idle connections kept aside between one search and the next.
const MAX_IDLE: usize = 8;

/// Text of a stored page.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct PageText {
    /// Headings of the page, separated by " · ".
    pub headings: String,
    pub body: String,
    /// When it was downloaded (Unix seconds).
    pub fetched: i64,
}

/// True if the index still stores the page text (indexes built before the
/// text was kept only in the store).
pub fn text_stored(schema: &Schema) -> bool {
    schema.get_field("body").map(|f| schema.get_field_entry(f).is_stored()).unwrap_or(false)
}

/// Store opened read-only, with connections reused across requests: each one
/// keeps its prepared queries.
pub struct Archive {
    path: PathBuf,
    pool: Mutex<Vec<Connection>>,
}

impl Archive {
    /// Store in the data folder; opened on first read.
    pub fn new(data: &Path) -> Self {
        Archive { path: data.join("crawl.db"), pool: Mutex::new(Vec::new()) }
    }

    fn take(&self) -> Result<Option<Connection>> {
        if let Some(c) = self.pool.lock().unwrap_or_else(|e| e.into_inner()).pop() {
            return Ok(Some(c));
        }
        if !self.path.exists() {
            return Ok(None);
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI;
        let c = Connection::open_with_flags(&self.path, flags)?;
        // The crawler or the index update may be writing at the same time.
        c.busy_timeout(Duration::from_secs(5))?;
        Ok(Some(c))
    }

    fn give_back(&self, c: Connection) {
        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        if pool.len() < MAX_IDLE {
            pool.push(c);
        }
    }

    /// Texts of several pages (store ids) with a single query. Pages the store
    /// no longer has are missing from the result; without a store, none.
    pub fn texts(&self, ids: &[u64]) -> Result<HashMap<u64, PageText>> {
        let mut out = HashMap::with_capacity(ids.len());
        if ids.is_empty() {
            return Ok(out);
        }
        let Some(c) = self.take()? else { return Ok(out) };
        let res = (|| -> Result<()> {
            let mut st = c.prepare_cached(
                "SELECT url_id, headings, body, body_z, fetched_at FROM pages
                 WHERE url_id IN (SELECT value FROM json_each(?1))",
            )?;
            let mut rows = st.query([serde_json::to_string(ids)?])?;
            while let Some(r) = rows.next()? {
                let id: i64 = r.get(0)?;
                let body = crate::store::unpack(r.get(2)?, r.get(3)?);
                out.insert(id as u64, PageText { headings: r.get(1)?, body, fetched: r.get(4)? });
            }
            Ok(())
        })();
        // A connection that returned an error is closed: the next one is reopened.
        if res.is_ok() {
            self.give_back(c);
        }
        res.map(|_| out)
    }

    /// Text of a page, if the store has it.
    pub fn text(&self, id: u64) -> Result<Option<PageText>> {
        Ok(self.texts(&[id])?.remove(&id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_from_store() {
        let dir = std::env::temp_dir().join(format!("scandaglio-pagetext-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Without a store: no text, no error.
        let a = Archive::new(&dir);
        assert!(a.texts(&[1, 2]).unwrap().is_empty());
        let c = crate::store::open(&dir.join("crawl.db")).unwrap();
        // One page with compressed text, one from an old store with plain text.
        c.execute(
            "INSERT INTO pages(url_id, final_url, title, description, headings, body, lang, simhash, http_status, fetched_at, body_z)
             VALUES (1, 'https://a.it/', 'A', '', 'Uno · Due', '', 'it', 0, 200, 11, ?1)",
            [crate::store::pack("testo compresso\nseconda riga")],
        )
        .unwrap();
        c.execute(
            "INSERT INTO pages(url_id, final_url, title, description, headings, body, lang, simhash, http_status, fetched_at)
             VALUES (2, 'https://b.it/', 'B', '', '', 'testo in chiaro', 'it', 0, 200, 22)",
            [],
        )
        .unwrap();
        drop(c);
        let a = Archive::new(&dir);
        let t = a.texts(&[1, 2, 3]).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(t[&1], PageText { headings: "Uno · Due".into(), body: "testo compresso\nseconda riga".into(), fetched: 11 });
        assert_eq!(t[&2].body, "testo in chiaro");
        // The connection goes back to the pool and is reused.
        assert_eq!(a.text(2).unwrap().unwrap().fetched, 22);
        assert_eq!(a.pool.lock().unwrap().len(), 1);
        assert!(a.text(3).unwrap().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
