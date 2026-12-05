//! Richieste HTTP: client, robots.txt, pagine con limite di dimensione.

use super::Fetched;
use crate::parse;
use anyhow::Result;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, CONTENT_TYPE, IF_MODIFIED_SINCE};
use std::time::Duration;
use texting_robots::Robot;
use url::Url;

/// Come il crawler si presenta ai siti (crawl.user_agent).
pub fn user_agent() -> String {
    crate::config::current().crawl.user_agent.clone()
}

pub(crate) fn build_client() -> Result<reqwest::Client> {
    let mut headers = HeaderMap::new();
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("text/html,application/xhtml+xml;q=0.9,*/*;q=0.1"),
    );
    let cfg = crate::config::current();
    Ok(reqwest::Client::builder()
        .user_agent(cfg.crawl.user_agent.as_str())
        .default_headers(headers)
        .timeout(Duration::from_secs(cfg.crawl.timeout_secs.max(1)))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::limited(5))
        .pool_max_idle_per_host(2)
        .build()?)
}

pub(crate) async fn read_capped(mut resp: reqwest::Response, cap: usize) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        body.extend_from_slice(&chunk);
        if body.len() > cap {
            break;
        }
    }
    Ok(body)
}

pub(crate) async fn fetch_robots(client: reqwest::Client, origin: String) -> (Option<Robot>, bool) {
    let url = format!("{origin}/robots.txt");
    let resp = match client.get(&url).timeout(Duration::from_secs(15)).send().await {
        Ok(r) => r,
        Err(_) => return (None, false),
    };
    let status = resp.status();
    if status.is_success() {
        match read_capped(resp, 512 * 1024).await {
            Ok(b) => (Robot::new(crate::config::current().crawl.robots_agent(), &b).ok(), true),
            Err(_) => (None, true),
        }
    } else if status.is_server_error() {
        // Server in errore: per prudenza il sito va considerato chiuso.
        (None, false)
    } else {
        // 4xx: nessun robots.txt, tutto permesso.
        (None, true)
    }
}

/// Scarica e analizza una pagina o un documento. `since`: per un ricontrollo,
/// chiede al server solo se è cambiata da allora (risposta 304 se no).
pub(crate) async fn fetch_page(client: reqwest::Client, url: Url, since: Option<i64>) -> Result<Fetched, String> {
    let mut req = client.get(url.clone());
    if let Some(t) = since.and_then(|t| chrono::DateTime::from_timestamp(t, 0)) {
        req = req.header(IF_MODIFIED_SINCE, t.format("%a, %d %b %Y %H:%M:%S GMT").to_string());
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let final_url = resp.url().clone();
    let ctype = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if status != 200 {
        return Ok(Fetched { final_url, status, parsed: None });
    }
    let len = resp.content_length().unwrap_or(0) as usize;
    let cfg = crate::config::current();
    let (max_page, max_doc) = (cfg.crawl.max_page_kb * 1024, cfg.crawl.max_document_kb * 1024);
    if let Some(kind) = parse::documents::kind_of(&ctype, &final_url) {
        if !cfg.crawl.documents || len > max_doc {
            return Ok(Fetched { final_url, status, parsed: None });
        }
        let bytes = read_capped(resp, max_doc).await?;
        let base = final_url.clone();
        let parsed = tokio::task::spawn_blocking(move || parse::documents::parse_document(&bytes, kind, &base))
            .await
            .map_err(|e| e.to_string())?;
        return Ok(Fetched { final_url, status, parsed });
    }
    let is_html = ctype.is_empty() || ctype.contains("text/html") || ctype.contains("xhtml");
    if !is_html || len > max_page {
        return Ok(Fetched { final_url, status, parsed: None });
    }
    let bytes = read_capped(resp, max_page).await?;
    let base = final_url.clone();
    let parsed = tokio::task::spawn_blocking(move || {
        let html = parse::decode(&bytes, &ctype);
        parse::parse(&html, &base)
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(Fetched { final_url, status, parsed: Some(parsed) })
}
