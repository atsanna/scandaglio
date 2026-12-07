// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Impostazioni condivise fra server pubblico, amministrazione e crawler, in
//! `data/settings.db`: pesi dei siti e segnalazioni. Ogni scrittura aumenta un
//! numero di versione, così gli altri processi sanno quando rileggere.

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

pub const FILE: &str = "settings.db";

/// Stati di una segnalazione.
pub const PENDING: &str = "in_attesa";
pub const APPROVED: &str = "approvata";
pub const REJECTED: &str = "rifiutata";
pub const INDEXED: &str = "indicizzata";

/// Peso di un sito nel ranking: 1 neutro, più alto promuove, 0 esclude.
#[derive(Clone, Debug)]
pub struct Boost {
    pub site: String,
    pub weight: f64,
    pub note: String,
    pub updated: i64,
}

#[derive(Clone, Debug)]
pub struct Suggestion {
    pub url: String,
    pub note: String,
    pub source: String,
    pub status: String,
    pub added: i64,
}

pub struct Settings {
    conn: Connection,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// "https://www.Esempio.it/x" → "esempio.it". Vale anche per i sottodomini.
pub fn normalize_site(input: &str) -> Option<String> {
    let s = input.trim().to_lowercase();
    let s = s.split("://").last().unwrap_or(&s);
    let host = s.split(['/', '?', '#']).next()?.split(':').next()?.trim_start_matches("www.");
    let ok = host.contains('.')
        && host.len() <= 253
        && host.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '-');
    ok.then(|| host.to_string())
}

impl Settings {
    pub fn open(data: &Path) -> Result<Self> {
        std::fs::create_dir_all(data)?;
        let conn = Connection::open(data.join(FILE))?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value INTEGER NOT NULL);
             INSERT OR IGNORE INTO meta(key, value) VALUES ('version', 0);
             CREATE TABLE IF NOT EXISTS boosts(
                 site TEXT PRIMARY KEY, weight REAL NOT NULL, note TEXT NOT NULL, updated INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS suggestions(
                 url TEXT PRIMARY KEY, note TEXT NOT NULL, source TEXT NOT NULL,
                 status TEXT NOT NULL, added INTEGER NOT NULL);",
        )?;
        Ok(Settings { conn })
    }

    /// Apre solo se il file esiste già (per chi legge e basta).
    pub fn open_existing(data: &Path) -> Result<Option<Self>> {
        if data.join(FILE).exists() { Self::open(data).map(Some) } else { Ok(None) }
    }

    pub fn version(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| r.get(0))?)
    }

    fn bump(&self) -> Result<()> {
        self.conn.execute("UPDATE meta SET value = value + 1 WHERE key = 'version'", [])?;
        Ok(())
    }

    pub fn boosts(&self) -> Result<Vec<Boost>> {
        let mut st = self.conn.prepare("SELECT site, weight, note, updated FROM boosts ORDER BY weight DESC, site")?;
        let rows = st.query_map([], |r| {
            Ok(Boost { site: r.get(0)?, weight: r.get(1)?, note: r.get(2)?, updated: r.get(3)? })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn set_boost(&self, site: &str, weight: f64, note: &str) -> Result<()> {
        anyhow::ensure!((0.0..=10.0).contains(&weight), "il peso va da 0 a 10");
        self.conn.execute(
            "INSERT INTO boosts(site, weight, note, updated) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(site) DO UPDATE SET weight = ?2, note = ?3, updated = ?4",
            params![site, weight, note, now()],
        )?;
        self.bump()
    }

    pub fn delete_boost(&self, site: &str) -> Result<()> {
        self.conn.execute("DELETE FROM boosts WHERE site = ?1", params![site])?;
        self.bump()
    }

    pub fn suggestions(&self) -> Result<Vec<Suggestion>> {
        let mut st = self.conn.prepare(
            "SELECT url, note, source, status, added FROM suggestions
             ORDER BY CASE status WHEN 'in_attesa' THEN 0 WHEN 'approvata' THEN 1 ELSE 2 END, added DESC",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Suggestion { url: r.get(0)?, note: r.get(1)?, source: r.get(2)?, status: r.get(3)?, added: r.get(4)? })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Aggiunge una segnalazione; `false` se l'indirizzo era già segnalato.
    pub fn add_suggestion(&self, url: &str, note: &str, source: &str, status: &str) -> Result<bool> {
        let n = self.conn.execute(
            "INSERT OR IGNORE INTO suggestions(url, note, source, status, added) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![url, note, source, status, now()],
        )?;
        if n > 0 {
            self.bump()?;
        }
        Ok(n > 0)
    }

    pub fn set_suggestion_status(&self, url: &str, status: &str) -> Result<()> {
        self.conn.execute("UPDATE suggestions SET status = ?1 WHERE url = ?2", params![status, url])?;
        self.bump()
    }

    pub fn delete_suggestion(&self, url: &str) -> Result<()> {
        self.conn.execute("DELETE FROM suggestions WHERE url = ?1", params![url])?;
        self.bump()
    }

    pub fn approved_urls(&self) -> Result<Vec<String>> {
        let mut st = self.conn.prepare("SELECT url FROM suggestions WHERE status = ?1")?;
        let rows = st.query_map(params![APPROVED], |r| r.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Segnalazioni pubbliche arrivate nelle ultime `secs` secondi (contro gli abusi).
    pub fn recent_public(&self, secs: i64) -> Result<i64> {
        let n: Option<i64> = self
            .conn
            .query_row(
                "SELECT count(*) FROM suggestions WHERE source = 'pubblico' AND added > ?1",
                params![now() - secs],
                |r| r.get(0),
            )
            .optional()?;
        Ok(n.unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn siti() {
        assert_eq!(normalize_site("https://www.Esempio.it/pagina?x=1").as_deref(), Some("esempio.it"));
        assert_eq!(normalize_site("it.wikipedia.org").as_deref(), Some("it.wikipedia.org"));
        assert_eq!(normalize_site("non valido"), None);
    }

    #[test]
    fn pesi_e_segnalazioni() {
        let dir = std::env::temp_dir().join(format!("scandaglio-test-{}", std::process::id()));
        let s = Settings::open(&dir).unwrap();
        let v0 = s.version().unwrap();
        s.set_boost("esempio.it", 3.0, "prova").unwrap();
        assert!(s.version().unwrap() > v0);
        assert_eq!(s.boosts().unwrap()[0].weight, 3.0);
        assert!(s.set_boost("x.it", 11.0, "").is_err());
        assert!(s.add_suggestion("https://a.it/", "", "pubblico", PENDING).unwrap());
        assert!(!s.add_suggestion("https://a.it/", "", "pubblico", PENDING).unwrap());
        s.set_suggestion_status("https://a.it/", APPROVED).unwrap();
        assert_eq!(s.approved_urls().unwrap(), vec!["https://a.it/"]);
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
    }
}
