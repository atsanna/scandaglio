// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Risorse caricate da una pagina (script, immagini, iframe, fogli di stile,
//! preconnessioni) e indirizzi scritti negli script in linea e nei blocchi
//! noscript: servono a contare i tracker di terze parti (vedi trackers).

use scraper::{Html, Selector};
use std::collections::HashSet;
use std::sync::LazyLock;
use url::Url;

/// Risorse lette al massimo da una pagina, e caratteri di script letti in tutto.
const MAX_RESOURCES: usize = 400;
const MAX_INLINE_CHARS: usize = 300_000;

static SEL_SRC: LazyLock<Selector> = LazyLock::new(|| Selector::parse("script[src], img[src], iframe[src], embed[src], source[src]").unwrap());
static SEL_LINK: LazyLock<Selector> = LazyLock::new(|| Selector::parse("link[href][rel]").unwrap());
static SEL_INLINE: LazyLock<Selector> = LazyLock::new(|| Selector::parse("script:not([src]), noscript").unwrap());

/// Tipi di <link> che caricano qualcosa o aprono una connessione.
const LINK_RELS: &[&str] = &["stylesheet", "preload", "modulepreload", "prefetch", "preconnect", "dns-prefetch"];

/// Indirizzi assoluti http(s) scritti in un testo: "https://…", "//…" e la
/// forma con le barre protette dei JSON ("https:\/\/…").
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
        // Prima delle barre: protocollo, virgolette, = o (; altrimenti è un commento o altro.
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

/// Le risorse della pagina, senza ripetizioni, al più MAX_RESOURCES.
pub(crate) fn extract(doc: &Html, base: &Url) -> Vec<Url> {
    let mut found: Vec<Url> = Vec::new();
    // Non urlnorm::normalize, che scarta immagini e script: qui servono proprio quelli.
    let abs = |h: &str| base.join(h.trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https"));
    for e in doc.select(&SEL_SRC) {
        if let Some(u) = e.attr("src").and_then(abs) {
            found.push(u);
        }
    }
    for e in doc.select(&SEL_LINK) {
        let rel = e.attr("rel").unwrap_or("").to_ascii_lowercase();
        if rel.split_whitespace().any(|r| LINK_RELS.contains(&r)) {
            // preconnect e dns-prefetch scrivono spesso solo "//sito".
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
        // Se il parser ha letto il noscript come elementi, le immagini sono già sopra.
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
    fn risorse_dagli_attributi() {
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
        // I link e il canonico non sono risorse.
        assert!(!r.iter().any(|u| u.contains("facebook.com/esempio")));
        assert!(!r.iter().any(|u| u.ends_with("/articolo")));
    }

    #[test]
    fn indirizzi_negli_script_e_noscript() {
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
