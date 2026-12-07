// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Site files for browsers and for other search engines: the icon,
//! robots.txt and sitemap.xml. Only the fixed pages are indexed (home, help,
//! advanced search, statistics, maps…): results, APIs, thumbnails and the
//! offline copies of packages stay out (they are endless or duplicates).

use super::layout::FAVICON_SVG;
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Redirect, Response};

/// Site address as the requester sees it: scheme from the proxy (X-Forwarded-Proto)
/// and host of the request, only if it has the shape of a name or an address.
fn base(h: &HeaderMap) -> String {
    let host = h
        .get("x-forwarded-host")
        .or_else(|| h.get(header::HOST))
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(',').next().unwrap_or("").trim())
        .filter(|v| !v.is_empty() && v.len() <= 255 && v.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c)))
        .unwrap_or("localhost");
    let proto = h
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(',').next().unwrap_or("").trim())
        .filter(|v| *v == "https" || *v == "http")
        .unwrap_or("http");
    format!("{proto}://{host}")
}

/// Fixed pages of the site, the ones worth making findable.
fn pages() -> Vec<&'static str> {
    let cfg = crate::config::current();
    let mut v = vec!["/", "/help", "/advanced", "/stats", "/settings", "/license"];
    if cfg.maps.enabled {
        v.push("/maps");
    }
    if cfg.ai.enabled {
        v.push("/ai-mode");
    }
    v
}

/// Paths not to crawl: results, APIs, thumbnails, map jobs and offline copies.
const DISALLOW: [&str; 18] = [
    "/search", "/lucky", "/suggest", "/cache", "/api/", "/img", "/ai", "/ai-mode?", "/similar-sites", "/report",
    "/weather", "/offline/",  "/maps/search", "/maps/near", "/maps/tile/", "/maps/sat/", "/maps/ortho/", "/maps/dem/",
];

pub(crate) async fn robots(h: HeaderMap) -> Response {
    let mut s = String::from("User-agent: *\n");
    for p in DISALLOW {
        s.push_str(&format!("Disallow: {p}\n"));
    }
    s.push_str("Disallow: /settings/save\nDisallow: /settings/look\nDisallow: /advanced/search\nDisallow: /offline-search/\n");
    s.push_str(&format!("\nSitemap: {}/sitemap.xml\n", base(&h)));
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::CACHE_CONTROL, "public, max-age=86400")], s).into_response()
}

pub(crate) async fn sitemap(h: HeaderMap) -> Response {
    let b = base(&h);
    let mut s = String::from(r#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
"#);
    for p in pages() {
        let prio = if p == "/" { "1.0" } else { "0.5" };
        s.push_str(&format!("  <url><loc>{}</loc><priority>{prio}</priority></url>\n", super::esc(&format!("{b}{p}"))));
    }
    s.push_str("</urlset>\n");
    ([(header::CONTENT_TYPE, "application/xml; charset=utf-8"), (header::CACHE_CONTROL, "public, max-age=86400")], s).into_response()
}

/// Tab icon (the logo), to be cached for a week.
pub(crate) async fn favicon() -> Response {
    ([(header::CONTENT_TYPE, "image/svg+xml"), (header::CACHE_CONTROL, "public, max-age=604800")], FAVICON_SVG).into_response()
}

/// Whoever still asks for /favicon.ico (old browsers, feed readers) gets the SVG.
pub(crate) async fn favicon_ico() -> Redirect {
    Redirect::permanent("/favicon.svg")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_address() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "scandaglio.esempio.it".parse().unwrap());
        assert_eq!(base(&h), "http://scandaglio.esempio.it");
        h.insert("x-forwarded-proto", "https".parse().unwrap());
        assert_eq!(base(&h), "https://scandaglio.esempio.it");
        h.insert(header::HOST, "evil.it/<script>".parse().unwrap());
        assert_eq!(base(&h), "https://localhost");
    }
}
