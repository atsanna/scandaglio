// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Log of crawler runs (the `runs` table of the store) and suggestions
//! approved in the admin panel.

use crate::settings::{self, Settings};
use crate::store::{DbMsg, ST_STORED};
use anyhow::Result;
use rusqlite::{params, Connection};
use std::path::Path;
use std::sync::mpsc::Sender;
use tracing::warn;

pub(crate) fn start_run(db_path: &Path, stored: usize) -> Result<i64> {
    let conn = Connection::open(db_path)?;
    // One crawl at a time: a run still marked "in corso" (running) was
    // interrupted without being able to close (process killed).
    conn.execute(
        "UPDATE runs SET status = 'interrotto', ended = coalesce(ended, started) WHERE status = 'in corso'",
        [],
    )?;
    conn.execute(
        "INSERT INTO runs(started, status, pages_start, pages_end, errors) VALUES (?1, 'in corso', ?2, ?2, 0)",
        params![chrono::Utc::now().timestamp(), stored as i64],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Progress (every 10 s) and closing of the run.
pub(crate) fn progress(db: &Sender<DbMsg>, id: i64, pages: usize, errors: usize, ended: bool, stopped: bool) {
    let status = match (ended, stopped) {
        (false, _) => "in corso",
        (true, true) => "interrotto",
        (true, false) => "finito",
    };
    let _ = db.send(DbMsg::Run { id, pages: pages as i64, errors: errors as i64, ended, status: status.into() });
}

pub(crate) fn approved_suggestions(data: &Path) -> Vec<String> {
    match Settings::open_existing(data).and_then(|s| s.map(|s| s.approved_urls()).transpose()) {
        Ok(v) => v.unwrap_or_default(),
        Err(e) => {
            warn!("suggestions not read: {e}");
            vec![]
        }
    }
}

/// Approved suggestions already stored are marked as indexed.
pub(crate) fn mark_indexed(data: &Path, approved: &[String]) {
    if approved.is_empty() {
        return;
    }
    let run = || -> Result<()> {
        let conn = Connection::open(data.join("crawl.db"))?;
        let s = Settings::open(data)?;
        for url in approved {
            let Some(u) = crate::urlnorm::parse_abs(url) else { continue };
            let stored: i64 = conn.query_row(
                "SELECT count(*) FROM urls WHERE url = ?1 AND status = ?2",
                params![u.as_str(), ST_STORED],
                |r| r.get(0),
            )?;
            if stored > 0 {
                s.set_suggestion_status(url, settings::INDEXED)?;
            }
        }
        Ok(())
    };
    if let Err(e) = run() {
        warn!("suggestion status not updated: {e}");
    }
}
