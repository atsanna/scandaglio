// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Import from Common Crawl: WET files contain the already extracted text of
//! tens of thousands of pages. They are read as a stream and the pages enter
//! the store like those fetched by the crawler, within the page limit and
//! with the per-language quota of the [import] section of the configuration.
//!
//! Sources: a local path, a URL, "ultimo" (the first file of the latest
//! crawl) or "tutti" (up to import.max_files files, skipping those already
//! imported, recorded in data/import/importati.txt).

mod remote;
mod wet;

pub use wet::read_wet;

use crate::store::{self, DbMsg, PageRec, ST_STORED};
use crate::text::simhash;
use crate::urlnorm;
use anyhow::{Context, Result};
use flate2::read::MultiGzDecoder;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use tracing::info;

const DONE_FILE: &str = "importati.txt";

fn key(url: &str) -> u64 {
    let mut h = DefaultHasher::new();
    url.hash(&mut h);
    h.finish()
}

/// State of the store for the import: known addresses, pages per language.
struct Archive {
    seen: HashSet<u64>,
    by_lang: HashMap<String, usize>,
    stored: usize,
    next_id: i64,
}

fn load_archive(db: &Path) -> Result<Archive> {
    let conn = store::open(db)?;
    let mut seen = HashSet::new();
    let mut st = conn.prepare("SELECT url FROM urls")?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        seen.insert(key(&r.get::<_, String>(0)?));
    }
    let by_lang: HashMap<String, usize> = conn
        .prepare("SELECT p.lang, count(*) FROM pages p JOIN urls u ON u.id = p.url_id WHERE u.origin IS NULL GROUP BY p.lang")?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize)))?
        .collect::<Result<_, _>>()?;
    let stored = by_lang.values().sum();
    let next_id = conn.query_row("SELECT coalesce(max(id), 0) + 1 FROM urls", [], |r| r.get(0))?;
    Ok(Archive { seen, by_lang, stored, next_id })
}

/// Imports from `source` until the store holds `max_pages` pages.
pub async fn run(data: &Path, source: &str, max_pages: usize) -> Result<()> {
    let cfg = crate::config::current();
    let dir = data.join("import");
    let files: Vec<String> = match source {
        "ultimo" => remote::wet_urls(&cfg.import.collection).await?.into_iter().take(1).collect(),
        "tutti" => {
            let done = std::fs::read_to_string(dir.join(DONE_FILE)).unwrap_or_default();
            let done: HashSet<&str> = done.lines().collect();
            remote::wet_urls(&cfg.import.collection).await?.into_iter().filter(|u| !done.contains(remote::file_name(u))).take(cfg.import.max_files).collect()
        }
        s => vec![s.to_string()],
    };
    std::fs::create_dir_all(data)?;
    let db_path = data.join("crawl.db");
    let mut arc = load_archive(&db_path)?;
    info!("store: {} pages, {} known addresses; files to import: {}", arc.stored, arc.seen.len(), files.len());
    for f in files {
        if arc.stored >= max_pages {
            info!("limit of {max_pages} pages reached");
            break;
        }
        let remote = f.starts_with("http://") || f.starts_with("https://");
        let path = if remote { remote::download(&dir, &f).await? } else { PathBuf::from(&f) };
        let db = db_path.clone();
        let (added, back) = tokio::task::spawn_blocking(move || import_file(&db, &path, arc, max_pages).map(|(n, a)| (n, (a, path)))).await??;
        let (a, path) = back;
        arc = a;
        info!("{}: {added} pages added, store at {}", path.display(), arc.stored);
        if remote {
            std::fs::create_dir_all(&dir)?;
            let mut log = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(DONE_FILE))?;
            std::io::Write::write_all(&mut log, format!("{}\n", remote::file_name(&f)).as_bytes())?;
            if !cfg.import.keep_files {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    Ok(())
}

/// Imports a WET file; returns the pages added and the updated state.
fn import_file(db_path: &Path, path: &Path, mut arc: Archive, max_pages: usize) -> Result<(usize, Archive)> {
    let cfg = crate::config::current();
    let (min_chars, share, warmup) = (cfg.import.min_text_chars, cfg.import.max_lang_share, cfg.crawl.lang_quota_warmup);
    let max_text = cfg.crawl.max_text_chars;
    let (db, writer) = store::spawn_writer(db_path.to_path_buf())?;
    let mut added = 0usize;
    let file = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    read_wet(MultiGzDecoder::new(file), |rec| {
        if arc.stored >= max_pages {
            return false;
        }
        let Some(u) = urlnorm::parse_abs(&rec.url) else { return true };
        if rec.text.chars().count() < min_chars || arc.seen.contains(&key(u.as_str())) {
            return true;
        }
        // Per-language quota, as in the crawler: no language beyond its share.
        let n_lang = arc.by_lang.get(&rec.lang).copied().unwrap_or(0);
        if share < 1.0 && arc.stored >= warmup && (n_lang + 1) as f64 > share * (arc.stored + 1) as f64 {
            return true;
        }
        arc.seen.insert(key(u.as_str()));
        let title: String = rec.text.lines().next().unwrap_or("").chars().take(200).collect();
        let body: String = rec.text.lines().skip(1).collect::<Vec<_>>().join("\n").chars().take(max_text).collect();
        let id = arc.next_id;
        arc.next_id += 1;
        let _ = db.send(DbMsg::Url { id, url: u.as_str().into(), host: urlnorm::host_key(&u), depth: 0 });
        let page = PageRec {
            final_url: u.as_str().into(),
            title,
            description: body.chars().take(240).collect(),
            headings: String::new(),
            simhash: simhash(&body),
            body,
            lang: rec.lang.clone(),
            http_status: 200,
            published: None,
            rich: String::new(),
            images: String::new(),
            og_image: String::new(),
            filetype: "html".into(),
            // The WET file only has the text: the page's trackers are unknown.
            trackers: crate::trackers::UNKNOWN,
            tracker_hosts: String::new(),
        };
        let _ = db.send(DbMsg::Done { id, status: ST_STORED, page: Some(page), links: vec![] });
        *arc.by_lang.entry(rec.lang).or_default() += 1;
        arc.stored += 1;
        added += 1;
        true
    })?;
    drop(db);
    writer.join().map_err(|_| anyhow::anyhow!("writer thread ended abnormally"))??;
    Ok((added, arc))
}
