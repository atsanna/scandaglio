// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Modalità aggiornamento: ricontrolla le pagine archiviate da più tempo e
//! decide cosa fare in base alla risposta (pulizia in crate::cleanup).

use super::{Crawler, Fetched, Job};
use crate::store::DbMsg;
use crate::urlnorm;
use anyhow::Result;
use rusqlite::{params, Connection};
use url::Url;

pub(crate) struct Stale {
    pub id: i64,
    pub url: String,
    pub depth: u32,
    pub fetched_at: i64,
}

/// Le pagine scaricate da più di `days` giorni, le più vecchie prima.
pub(crate) fn load_stale(conn: &Connection, days: u64, limit: usize) -> Result<Vec<Stale>> {
    let before = chrono::Utc::now().timestamp() - (days as i64) * 86_400;
    let mut st = conn.prepare(
        "SELECT u.id, u.url, u.depth, p.fetched_at FROM pages p JOIN urls u ON u.id = p.url_id
         WHERE p.fetched_at < ?1 AND u.origin IS NULL ORDER BY p.fetched_at LIMIT ?2",
    )?;
    let rows = st.query_map(params![before, limit as i64], |r| {
        Ok(Stale { id: r.get(0)?, url: r.get(1)?, depth: r.get(2)?, fetched_at: r.get(3)? })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

impl Crawler {
    fn spacing(&self) -> i64 {
        self.cfg.refresh.as_ref().map_or(86_400, |r| r.failure_spacing_hours * 3600)
    }

    /// Mette in coda i ricontrolli; i loro siti passano davanti (non contano nel limite di pagine).
    pub(crate) fn add_refresh_jobs(&mut self, stale: Vec<Stale>) -> usize {
        let mut n = 0;
        for s in stale {
            let Ok(url) = Url::parse(&s.url) else { continue };
            let host = urlnorm::host_key(&url);
            self.fetched_final.remove(url.as_str());
            self.refetch.insert(s.id);
            let h = self.host_mut(&host);
            h.suggested = true;
            h.taken = h.taken.saturating_sub(1);
            h.queue.push_back(Job { refresh: Some(s.fetched_at), ..Job::new(s.id, url, s.depth) });
            self.queued += 1;
            self.schedule(&host);
            n += 1;
        }
        n
    }

    /// Esito di un ricontrollo. `true` se è già stato gestito qui; `false` se la
    /// pagina è stata riscaricata e va archiviata come sempre.
    pub(crate) fn refresh_outcome(&mut self, job: &Job, result: &Result<Fetched, String>) -> bool {
        let (spacing, threshold) = (self.spacing(), self.cfg.refresh.as_ref().map_or(3, |r| r.failures_before_removal));
        let msg = match result {
            Err(_) => DbMsg::PageFail { id: job.id, spacing, threshold },
            Ok(f) => match f.status {
                304 => DbMsg::Touch { id: job.id },
                404 | 410 => DbMsg::Gone { id: job.id, reason: format!("non esiste più ({})", f.status) },
                429 | 500..=599 => DbMsg::PageFail { id: job.id, spacing, threshold },
                200 => match &f.parsed {
                    Some(p) if !p.noindex => return false,
                    Some(_) => DbMsg::Gone { id: job.id, reason: "chiede di non essere indicizzata".into() },
                    None => DbMsg::Gone { id: job.id, reason: "non è più una pagina indicizzabile".into() },
                },
                s => DbMsg::Gone { id: job.id, reason: format!("risposta {s}") },
            },
        };
        self.refetch.remove(&job.id);
        if matches!(msg, DbMsg::Gone { .. }) {
            self.stored = self.stored.saturating_sub(1);
        }
        let _ = self.db.send(msg);
        true
    }

    /// Esito del robots.txt di un sito in aggiornamento: conta i siti irraggiungibili.
    pub(crate) fn refresh_host(&mut self, host: &str, reachable: bool) {
        let Some(r) = &self.cfg.refresh else { return };
        let msg = if reachable {
            DbMsg::HostOk { host: host.into() }
        } else {
            DbMsg::HostFail { host: host.into(), spacing: r.failure_spacing_hours * 3600, threshold: r.site_failures_before_removal }
        };
        let _ = self.db.send(msg);
    }
}
