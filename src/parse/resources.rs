// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Resources loaded by a page (scripts, images, iframes, stylesheets,
//! preconnects) and addresses written in inline scripts and noscript blocks:
//! used to count third-party trackers (see trackers).

use scraper::{Html, Selector};
use std::collections::HashSet;
use std::sync::LazyLock;
use url::Url;

/// Maximum resources read from a page, and total script characters read.
const MAX_RESOURCES: usize = 400;
const MAX_INLINE_CHARS: usize = 300_000;

static SEL_SRC: LazyLock<Selector> = LazyLock::new(|| Selector::parse("script[src], img[src], iframe[src], embed[src], source[src]").unwrap());
static SEL_LINK: LazyLock<Selector> = LazyLock::new(|| Selector::parse("link[href][rel]").unwrap());
static SEL_INLINE: LazyLock<Selector> = LazyLock::new(|| Selector::parse("script:not([src]), noscript").unwrap());

/// <link> types that load something or open a connection.
const LINK_RELS: &[&str] = &["stylesheet", "preload", "modulepreload", "prefetch", "preconnect", "dns-prefetch"];

/// Absolute http(s) addresses written in a text: "https://…", "//…" and the
/// JSON form with escaped slashes ("https:\/\/…").
fn urls_in_text(text: &str, out: &mut Vec<Url>) {
    let unescaped;
    let text = if text.contains("\\/") {
        unescaped = text.replace("\\/", "/");
        unescaped.as_str()
    } else {
        text
    };
    let mut from = 0;
    while let Some(i) = text[from..].find("//").map(|i| from + i) {
        from = i + 2;
        // Before the slashes: scheme, quotes, = or (; otherwise it is a comment or something else.
        if !matches!(text[..i].chars().next_back(), Some(':' | '"' | '\'' | '=' | '(' | ' ' | '`')) {
            continue;
        }
        let after = &text[from..];
        let end = after.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))).unwrap_or(after.len());
        let host = &after[..end];
        let tld_ok = host.rsplit('.').next().is_some_and(|t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphabetic()));
        if !host.contains('.') || !tld_ok {
            continue;
        }
        let path_end = after[end..]
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>' | ')'))
            .map_or(after.len(), |p| end + p);
        let path = &after[end..path_end];
        let path = if path.starts_with(['/', '?', ':']) { path } else { "" };
        if let Ok(u) = Url::parse(&format!("https://{host}{path}")) {
            out.push(u);
        }
        from += end;
    }
}

/// The page's resources, without duplicates, at most MAX_RESOURCES.
pub(crate) fn extract(doc: &Html, base: &Url) -> Vec<Url> {
    let mut found: Vec<Url> = Vec::new();
    // Not urlnorm::normalize, which discards images and scripts: those are exactly what we need here.
    let abs = |h: &str| base.join(h.trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https"));
    for e in doc.select(&SEL_SRC) {
        if let Some(u) = e.attr("src").and_then(abs) {
            found.push(u);
        }
    }
    for e in doc.select(&SEL_LINK) {
        let rel = e.attr("rel").unwrap_or("").to_ascii_lowercase();
        if rel.split_whitespace().any(|r| LINK_RELS.contains(&r)) {
            // preconnect and dns-prefetch often write just "//site".
            if let Some(u) = e.attr("href").and_then(abs) {
                found.push(u);
            }
        }
    }
    let mut budget = MAX_INLINE_CHARS;
    for e in doc.select(&SEL_INLINE) {
        if budget == 0 {
            break;
        }
        let text: String = e.text().collect();
        let cut = text.char_indices().nth(budget).map_or(text.len(), |(i, _)| i);
        budget = budget.saturating_sub(text.len());
        urls_in_text(&text[..cut], &mut found);
        // If the parser read the noscript as elements, the images are already above.
    }
    let mut seen: HashSet<String> = HashSet::new();
    found.retain(|u| seen.insert(u.as_str().to_string()));
    found.truncate(MAX_RESOURCES);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn res(html: &str) -> Vec<String> {
        let doc = Html::parse_document(html);
        extract(&doc, &Url::parse("https://www.esempio.it/articolo").unwrap()).into_iter().map(|u| u.to_string()).collect()
    }

    #[test]
    fn resources_from_attributes() {
        let r = res(r#"<html><head>
            <script async src="https://www.googletagmanager.com/gtag/js?id=G-1"></script>
            <link rel="stylesheet" href="/stile.css"><link rel="preconnect" href="//fonts.gstatic.com">
            <link rel="canonical" href="https://www.esempio.it/articolo"></head>
            <body><img src="/logo.png"><iframe src="https://www.youtube.com/embed/x"></iframe>
            <a href="https://www.facebook.com/esempio">seguici</a></body></html>"#);
        assert!(r.contains(&"https://www.googletagmanager.com/gtag/js?id=G-1".to_string()), "{r:?}");
        assert!(r.contains(&"https://www.esempio.it/stile.css".to_string()));
        assert!(r.contains(&"https://fonts.gstatic.com/".to_string()));
        assert!(r.contains(&"https://www.esempio.it/logo.png".to_string()));
        assert!(r.contains(&"https://www.youtube.com/embed/x".to_string()));
        // Links and the canonical are not resources.
        assert!(!r.iter().any(|u| u.contains("facebook.com/esempio")));
        assert!(!r.iter().any(|u| u.ends_with("/articolo")));
    }

    #[test]
    fn addresses_in_scripts_and_noscript() {
        let r = res(r#"<html><head><script>
            !function(f,b,e,v){t.src=v}(window,document,'script','https://connect.facebook.net/en_US/fbevents.js');
            var cfg = {"u":"https:\/\/static.hotjar.com\/c\/hotjar-1.js"}; // commento //non-un-indirizzo
            </script></head><body>
            <noscript><img height="1" width="1" src="https://www.facebook.com/tr?id=123&ev=PageView&noscript=1"/></noscript>
            </body></html>"#);
        assert!(r.iter().any(|u| u.starts_with("https://connect.facebook.net/en_US/fbevents.js")), "{r:?}");
        assert!(r.iter().any(|u| u.starts_with("https://static.hotjar.com/c/hotjar-1.js")), "{r:?}");
        assert!(r.iter().any(|u| u.starts_with("https://www.facebook.com/tr?id=123")), "{r:?}");
        assert!(!r.iter().any(|u| u.contains("non-un-indirizzo")));
    }
}
