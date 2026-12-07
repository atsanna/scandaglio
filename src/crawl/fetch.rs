// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! HTTP requests: client, robots.txt, pages with a size limit.

use super::Fetched;
use crate::parse;
use anyhow::Result;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, CONTENT_TYPE, IF_MODIFIED_SINCE};
use std::time::Duration;
use texting_robots::Robot;
use url::Url;

/// How the crawler introduces itself to sites (crawl.user_agent).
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
    Ok(crate::netguard::guard(reqwest::Client::builder())
        .user_agent(cfg.crawl.user_agent.as_str())
        .default_headers(headers)
        .timeout(Duration::from_secs(cfg.crawl.timeout_secs.max(1)))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::custom(|a| {
            if a.previous().len() >= 5 {
                a.error("too many redirects")
            } else if !crate::netguard::url_allowed(a.url()) {
                a.error("redirect to the internal network")
            } else if is_downgrade(a.previous().last(), a.url()) {
                // From https to http on the same site: stop and try https (see fetch_page).
                a.stop()
            } else {
                a.follow()
            }
        }))
        .pool_max_idle_per_host(2)
        .build()?)
}

fn same_site(a: &Url, b: &Url) -> bool {
    let h = |u: &Url| u.host_str().unwrap_or("").trim_start_matches("www.").to_string();
    h(a) == h(b)
}

/// A redirect that goes from https to http on the same site.
fn is_downgrade(from: Option<&Url>, to: &Url) -> bool {
    from.is_some_and(|f| f.scheme() == "https" && to.scheme() == "http" && same_site(f, to))
}

/// https address in place of a redirect to http on the same site, as browsers
/// do: some sites redirect to http and then answer 404 there.
fn upgraded_location(resp: &reqwest::Response) -> Option<Url> {
    if !resp.status().is_redirection() {
        return None;
    }
    let loc = resp.headers().get(reqwest::header::LOCATION)?.to_str().ok()?;
    let mut to = resp.url().join(loc).ok()?;
    if !is_downgrade(Some(resp.url()), &to) {
        return None;
    }
    to.set_scheme("https").ok()?;
    Some(to)
}

/// Sends the request, retrying up to 3 times with growing pauses if the
/// connection or name resolution fails (unstable networks and DNS).
async fn send_retry(req: reqwest::RequestBuilder) -> Result<reqwest::Response, reqwest::Error> {
    let mut wait = 1;
    loop {
        let attempt = req.try_clone().expect("GET request without a body");
        match attempt.send().await {
            Err(e) if e.is_connect() && wait <= 4 => {
                tokio::time::sleep(Duration::from_secs(wait)).await;
                wait *= 2;
            }
            other => return other,
        }
    }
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
    let resp = match send_retry(client.get(&url).timeout(Duration::from_secs(15))).await {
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
        // Server error: to be safe, the site is treated as closed.
        (None, false)
    } else {
        // 4xx: no robots.txt, everything allowed.
        (None, true)
    }
}

/// Fetches and parses a page or a document. `since`: for a recheck, asks the
/// server only whether it changed since then (304 response if not).
pub(crate) async fn fetch_page(client: reqwest::Client, url: Url, since: Option<i64>) -> Result<Fetched, String> {
    let mut req = client.get(url.clone());
    if let Some(t) = since.and_then(|t| chrono::DateTime::from_timestamp(t, 0)) {
        req = req.header(IF_MODIFIED_SINCE, t.format("%a, %d %b %Y %H:%M:%S GMT").to_string());
    }
    let mut resp = send_retry(req).await.map_err(|e| e.to_string())?;
    if let Some(https) = upgraded_location(&resp) {
        resp = send_retry(client.get(https)).await.map_err(|e| e.to_string())?;
    }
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
