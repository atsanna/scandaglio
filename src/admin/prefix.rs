// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Amministrazione sotto un prefisso (admin.base_path, per esempio "/admin" dietro
//! Traefik): le pagine scrivono i link dalla radice ("/siti"), qui si aggiunge il
//! prefisso ai link delle pagine HTML e ai rinvii (Location).

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, HeaderValue};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// Aggiunge `base` ai percorsi che cominciano con "/" negli attributi href, action e src.
pub fn rewrite(html: &str, base: &str) -> String {
    let mut out = html.to_string();
    for attr in ["href=\"/", "action=\"/", "src=\"/"] {
        let with = format!("{}{base}/", &attr[..attr.len() - 1]);
        out = out.replace(attr, &with);
        // Niente doppio prefisso né link protocol-relative («//host») toccati.
        out = out.replace(&format!("{with}/"), &format!("{}//", &attr[..attr.len() - 1])).replace(&format!("{with}{}/", &base[1..]), &with);
    }
    // La pagina principale è il prefisso stesso, senza barra finale.
    out.replace(&format!("=\"{base}/\""), &format!("=\"{base}\""))
}

fn location(loc: &str, base: &str) -> Option<String> {
    let under = loc == base || loc.starts_with(&format!("{base}/")) || loc.starts_with(&format!("{base}?"));
    (loc.starts_with('/') && !loc.starts_with("//") && !under).then(|| if loc == "/" { base.to_string() } else { format!("{base}{loc}") })
}

pub async fn links(req: Request, next: Next) -> Response {
    let base = super::base_path();
    let mut r = next.run(req).await;
    if base.is_empty() {
        return r;
    }
    if let Some(new) = r.headers().get(header::LOCATION).and_then(|v| v.to_str().ok()).and_then(|l| location(l, &base)) {
        if let Ok(v) = HeaderValue::from_str(&new) {
            r.headers_mut().insert(header::LOCATION, v);
        }
    }
    let html = r.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|c| c.starts_with("text/html"));
    if !html {
        return r;
    }
    let (mut parts, body) = r.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, 64 << 20).await else {
        return axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let text = rewrite(&String::from_utf8_lossy(&bytes), &base);
    parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(parts, Body::from(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefisso_ai_link() {
        let h = r#"<a href="/">h</a><a href="/siti?x=1">s</a><form action="/lavori/avvia"></form><a href="//x.it/">e</a><a href="/admin/sito">g</a><a href="https://a.it/">a</a>"#;
        assert_eq!(
            rewrite(h, "/admin"),
            r#"<a href="/admin">h</a><a href="/admin/siti?x=1">s</a><form action="/admin/lavori/avvia"></form><a href="//x.it/">e</a><a href="/admin/sito">g</a><a href="https://a.it/">a</a>"#
        );
        assert_eq!(location("/lavori?ok=1", "/admin").as_deref(), Some("/admin/lavori?ok=1"));
        assert_eq!(location("/", "/admin").as_deref(), Some("/admin"));
        assert_eq!(location("/admin/siti", "/admin"), None);
    }
}
