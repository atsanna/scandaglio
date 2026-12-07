// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! File del sito per i browser e per gli altri motori di ricerca: l'icona,
//! robots.txt e sitemap.xml. Si indicizzano solo le pagine fisse (home, guida,
//! ricerca avanzata, statistiche, mappe…): i risultati, le API, le miniature e le
//! copie offline dei pacchetti restano fuori (sono infinite o duplicati).

use super::layout::FAVICON_SVG;
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Redirect, Response};

/// Indirizzo del sito come lo vede chi chiede: schema dal proxy (X-Forwarded-Proto)
/// e host della richiesta, solo se ha la forma di un nome o di un indirizzo.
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

/// Pagine fisse del sito, quelle che vale la pena far trovare.
fn pages() -> Vec<&'static str> {
    let cfg = crate::config::current();
    let mut v = vec!["/", "/aiuto", "/avanzata", "/stats", "/impostazioni", "/licenza"];
    if cfg.maps.enabled {
        v.push("/mappe");
    }
    if cfg.ai.enabled {
        v.push("/modalita-ai");
    }
    v
}

/// Percorsi da non scandire: risultati, API, miniature, lavori della mappa e copie offline.
const DISALLOW: [&str; 18] = [
    "/search", "/fortunato", "/suggest", "/cache", "/api/", "/img", "/ai", "/modalita-ai?", "/siti-simili", "/segnala",
    "/meteo", "/offline/",  "/mappe/cerca", "/mappe/vicino", "/mappe/tile/", "/mappe/sat/", "/mappe/orto/", "/mappe/dem/",
];

pub(crate) async fn robots(h: HeaderMap) -> Response {
    let mut s = String::from("User-agent: *\n");
    for p in DISALLOW {
        s.push_str(&format!("Disallow: {p}\n"));
    }
    s.push_str("Disallow: /impostazioni/salva\nDisallow: /impostazioni/aspetto\nDisallow: /avanzata/cerca\nDisallow: /offline-cerca/\n");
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

/// Icona della scheda (il logo), da tenere in cache una settimana.
pub(crate) async fn favicon() -> Response {
    ([(header::CONTENT_TYPE, "image/svg+xml"), (header::CACHE_CONTROL, "public, max-age=604800")], FAVICON_SVG).into_response()
}

/// Chi chiede ancora /favicon.ico (browser vecchi, lettori di feed) trova l'SVG.
pub(crate) async fn favicon_ico() -> Redirect {
    Redirect::permanent("/favicon.svg")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indirizzo_del_sito() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "scandaglio.esempio.it".parse().unwrap());
        assert_eq!(base(&h), "http://scandaglio.esempio.it");
        h.insert("x-forwarded-proto", "https".parse().unwrap());
        assert_eq!(base(&h), "https://scandaglio.esempio.it");
        h.insert(header::HOST, "evil.it/<script>".parse().unwrap());
        assert_eq!(base(&h), "https://localhost");
    }
}
