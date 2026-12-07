// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Scorciatoie «!bang»: `!w roma` apre la ricerca di «roma» su Wikipedia,
//! `!gh scandaglio` su GitHub e così via. L'elenco sta in data/settings.db
//! (tabella bangs), parte da quello qui sotto e si modifica dall'amministrazione.
//! Nell'indirizzo, {q} è la ricerca e {lang} la lingua dell'interfaccia.

use anyhow::Result;
use rusqlite::{params, Connection};
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Bang {
    pub key: String,
    pub name: String,
    pub url: String,
}

/// Elenco iniziale, scritto alla prima apertura.
const DEFAULTS: &[(&str, &str, &str)] = &[
    ("w", "Wikipedia", "https://{lang}.wikipedia.org/w/index.php?search={q}"),
    ("wen", "Wikipedia (English)", "https://en.wikipedia.org/w/index.php?search={q}"),
    ("wt", "Wiktionary", "https://{lang}.wiktionary.org/w/index.php?search={q}"),
    ("osm", "OpenStreetMap", "https://www.openstreetmap.org/search?query={q}"),
    ("gh", "GitHub", "https://github.com/search?q={q}"),
    ("so", "Stack Overflow", "https://stackoverflow.com/search?q={q}"),
    ("mdn", "MDN Web Docs", "https://developer.mozilla.org/search?q={q}"),
    ("rs", "docs.rs", "https://docs.rs/releases/search?query={q}"),
    ("crates", "crates.io", "https://crates.io/search?q={q}"),
    ("yt", "YouTube", "https://www.youtube.com/results?search_query={q}"),
    ("arxiv", "arXiv", "https://arxiv.org/search/?query={q}&searchtype=all"),
    ("imdb", "IMDb", "https://www.imdb.com/find/?q={q}"),
];

fn open(data: &Path) -> Result<Connection> {
    std::fs::create_dir_all(data)?;
    let c = Connection::open(data.join(crate::settings::FILE))?;
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value INTEGER NOT NULL);
         INSERT OR IGNORE INTO meta(key, value) VALUES ('version', 0);
         CREATE TABLE IF NOT EXISTS bangs(key TEXT PRIMARY KEY, name TEXT NOT NULL, url TEXT NOT NULL);",
    )?;
    let seeded: bool = c.query_row("SELECT count(*) FROM meta WHERE key = 'bangs_seeded'", [], |r| r.get::<_, i64>(0))? > 0;
    if !seeded {
        for (k, n, u) in DEFAULTS {
            c.execute("INSERT OR IGNORE INTO bangs(key, name, url) VALUES (?1, ?2, ?3)", params![k, n, u])?;
        }
        c.execute("INSERT OR IGNORE INTO meta(key, value) VALUES ('bangs_seeded', 1)", [])?;
    }
    Ok(c)
}

fn bump(c: &Connection) -> Result<()> {
    c.execute("UPDATE meta SET value = value + 1 WHERE key = 'version'", [])?;
    Ok(())
}

pub fn list(data: &Path) -> Result<Vec<Bang>> {
    let c = open(data)?;
    let mut st = c.prepare("SELECT key, name, url FROM bangs ORDER BY key")?;
    let rows = st.query_map([], |r| Ok(Bang { key: r.get(0)?, name: r.get(1)?, url: r.get(2)? }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Le scorciatoie per chiave, per il server.
pub fn map(data: &Path) -> HashMap<String, Bang> {
    list(data).unwrap_or_default().into_iter().map(|b| (b.key.clone(), b)).collect()
}

pub fn set(data: &Path, key: &str, name: &str, url: &str) -> Result<()> {
    let key = key.trim().trim_start_matches('!').to_lowercase();
    anyhow::ensure!(!key.is_empty() && key.len() <= 20 && key.chars().all(|c| c.is_ascii_alphanumeric()), "la scorciatoia va scritta con lettere e cifre, senza spazi");
    anyhow::ensure!((url.starts_with("https://") || url.starts_with("http://")) && url.contains("{q}"), "l'indirizzo deve iniziare con https:// e contenere {{q}} al posto della ricerca");
    let c = open(data)?;
    c.execute(
        "INSERT INTO bangs(key, name, url) VALUES (?1, ?2, ?3) ON CONFLICT(key) DO UPDATE SET name = ?2, url = ?3",
        params![key, name.trim(), url.trim()],
    )?;
    bump(&c)
}

pub fn delete(data: &Path, key: &str) -> Result<()> {
    let c = open(data)?;
    c.execute("DELETE FROM bangs WHERE key = ?1", params![key])?;
    bump(&c)
}

/// "!w roma", "roma !w" → ("w", "roma"). None se la ricerca non ha una scorciatoia.
pub fn parse(q: &str) -> Option<(String, String)> {
    let words: Vec<&str> = q.split_whitespace().collect();
    let is_bang = |w: &str| w.len() >= 2 && w.starts_with('!') && w[1..].chars().all(|c| c.is_ascii_alphanumeric());
    let pos = if words.first().is_some_and(|w| is_bang(w)) { 0 } else if words.last().is_some_and(|w| is_bang(w)) { words.len() - 1 } else { return None };
    let key = words[pos][1..].to_lowercase();
    let rest: Vec<&str> = words.iter().enumerate().filter(|(i, _)| *i != pos).map(|(_, w)| *w).collect();
    Some((key, rest.join(" ")))
}

/// Indirizzo di destinazione; senza ricerca, la pagina principale del sito.
pub fn target(b: &Bang, rest: &str, lang: &str) -> String {
    let url = b.url.replace("{lang}", lang);
    if rest.trim().is_empty() {
        return url::Url::parse(&url).map(|u| format!("{}://{}/", u.scheme(), u.host_str().unwrap_or(""))).unwrap_or(url);
    }
    let q: String = url::form_urlencoded::byte_serialize(rest.as_bytes()).collect();
    url.replace("{q}", &q)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scorciatoie() {
        assert_eq!(parse("!w roma antica"), Some(("w".into(), "roma antica".into())));
        assert_eq!(parse("roma !W"), Some(("w".into(), "roma".into())));
        assert_eq!(parse("ciao! come va"), None);
        assert_eq!(parse("prezzo ! offerta"), None);
        let b = Bang { key: "w".into(), name: "Wikipedia".into(), url: DEFAULTS[0].2.into() };
        assert_eq!(target(&b, "roma antica", "it"), "https://it.wikipedia.org/w/index.php?search=roma+antica");
        assert_eq!(target(&b, "", "en"), "https://en.wikipedia.org/");
    }
}
