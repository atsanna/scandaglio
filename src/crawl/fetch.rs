//! Richieste HTTP: client, robots.txt, pagine con limite di dimensione.

use super::Fetched;
use crate::parse;
use anyhow::Result;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, CONTENT_TYPE};
use std::time::Duration;
use texting_robots::Robot;
use url::Url;

pub const USER_AGENT: &str = "ScandaglioBot/0.1 (motore di ricerca sperimentale)";

pub(crate) const ROBOTS_AGENT: &str = "ScandaglioBot";

pub(crate) const MAX_BODY: usize = 3 * 1024 * 1024;

pub(crate) fn build_client() -> Result<reqwest::Client> {
    let mut headers = HeaderMap::new();
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("text/html,application/xhtml+xml;q=0.9,*/*;q=0.1"),
    );
    Ok(reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .default_headers(headers)
        .timeout(Duration::from_secs(20))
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
            Ok(b) => (Robot::new(ROBOTS_AGENT, &b).ok(), true),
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

pub(crate) async fn fetch_page(client: reqwest::Client, url: Url) -> Result<Fetched, String> {
    let resp = client.get(url.clone()).send().await.map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let final_url = resp.url().clone();
    let ctype = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_html = ctype.is_empty() || ctype.contains("text/html") || ctype.contains("xhtml");
    if status != 200 || !is_html || resp.content_length().unwrap_or(0) as usize > MAX_BODY {
        return Ok(Fetched { final_url, status, parsed: None });
    }
    let bytes = read_capped(resp, MAX_BODY).await?;
    let base = final_url.clone();
    let parsed = tokio::task::spawn_blocking(move || {
        let html = parse::decode(&bytes, &ctype);
        parse::parse(&html, &base)
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(Fetched { final_url, status, parsed: Some(parsed) })
}
