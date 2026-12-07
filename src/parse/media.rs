// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Immagini, immagine di anteprima, rinvio automatico e feed di una pagina.

use crate::urlnorm;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use url::Url;

/// Immagini tenute per pagina, le più descritte.

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Image {
    pub url: String,
    /// Testo alternativo o didascalia.
    pub alt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

pub struct Media {
    pub images: Vec<Image>,
    pub og_image: Option<Url>,
    pub refresh: Option<Url>,
    pub feeds: Vec<Url>,
}

static SEL_IMG: LazyLock<Selector> = LazyLock::new(|| Selector::parse("img[src], img[data-src]").unwrap());
static SEL_FIG: LazyLock<Selector> = LazyLock::new(|| Selector::parse("figure").unwrap());
static SEL_CAP: LazyLock<Selector> = LazyLock::new(|| Selector::parse("figcaption").unwrap());
static SEL_META: LazyLock<Selector> = LazyLock::new(|| Selector::parse("meta").unwrap());
static SEL_ALT: LazyLock<Selector> = LazyLock::new(|| Selector::parse("link[rel~=alternate][href]").unwrap());

/// Indirizzo assoluto di un'immagine, senza le icone e i pixel di tracciamento.
fn image_url(base: &Url, src: &str) -> Option<Url> {
    let src = src.trim();
    if src.starts_with("data:") || src.is_empty() {
        return None;
    }
    let u = base.join(src).ok()?;
    let path = u.path().to_ascii_lowercase();
    let image_ext = [".jpg", ".jpeg", ".png", ".webp", ".gif", ".avif"].iter().any(|e| path.ends_with(e));
    let noise = ["sprite", "icon", "logo", "pixel", "spacer", "blank", "tracking"].iter().any(|w| path.contains(w));
    (matches!(u.scheme(), "http" | "https") && image_ext && !noise).then_some(u)
}

fn dim(v: Option<&str>) -> Option<u32> {
    v.and_then(|s| s.trim().trim_end_matches("px").parse().ok())
}

/// "0; url=https://…" → l'indirizzo.
fn refresh_target(base: &Url, content: &str) -> Option<Url> {
    let lower = content.to_ascii_lowercase();
    let i = lower.find("url=")?;
    let target = content[i + 4..].trim().trim_matches(['\'', '"']);
    urlnorm::normalize(base, target)
}

pub fn extract(doc: &Html, base: &Url) -> Media {
    let mut images: Vec<Image> = Vec::new();
    let mut captions: Vec<(String, String)> = Vec::new();
    for fig in doc.select(&SEL_FIG) {
        // Testo visibile della didascalia: senza <style> e <script> (Wikipedia ci mette dei fogli di stile).
        let cap = fig.select(&SEL_CAP).next().map(|c| super::extract::extract_text(*c, false).replace('\n', " ")).map(|t| super::extract::collapse(&t));
        if let (Some(cap), Some(img)) = (cap, fig.select(&SEL_IMG).next()) {
            if let Some(src) = img.attr("src").or(img.attr("data-src")) {
                captions.push((src.to_string(), cap));
            }
        }
    }
    let cfg = crate::config::current();
    let max = cfg.crawl.max_images_per_page;
    // Con le immagini cercate per contenuto (images.enabled) servono anche quelle
    // senza descrizione: occupano i posti lasciati liberi da quelle descritte.
    let keep_undescribed = cfg.images.enabled;
    let mut undescribed: Vec<Image> = Vec::new();
    for img in doc.select(&SEL_IMG) {
        let Some(src) = img.attr("src").or(img.attr("data-src")) else { continue };
        let (w, h) = (dim(img.attr("width")), dim(img.attr("height")));
        if w.is_some_and(|w| w < 120) || h.is_some_and(|h| h < 90) {
            continue;
        }
        let alt = captions
            .iter()
            .find(|(s, _)| s == src)
            .map(|(_, c)| c.clone())
            .or_else(|| img.attr("alt").map(super::extract::collapse))
            .unwrap_or_default();
        if alt.chars().count() < 4 {
            if keep_undescribed
                && undescribed.len() < max
                && let Some(u) = image_url(base, src).filter(|u| !undescribed.iter().any(|i| i.url == u.as_str()))
            {
                undescribed.push(Image { url: u.into(), alt: String::new(), width: w, height: h });
            }
            continue;
        }
        let Some(u) = image_url(base, src) else { continue };
        if images.iter().any(|i| i.url == u.as_str()) {
            continue;
        }
        images.push(Image { url: u.into(), alt: alt.chars().take(200).collect(), width: w, height: h });
        if images.len() >= max {
            break;
        }
    }
    for i in undescribed {
        if images.len() >= max {
            break;
        }
        if !images.iter().any(|x| x.url == i.url) {
            images.push(i);
        }
    }
    let (mut og_image, mut refresh) = (None, None);
    for m in doc.select(&SEL_META) {
        let prop = m.attr("property").or(m.attr("name")).unwrap_or("").to_ascii_lowercase();
        let content = m.attr("content").unwrap_or("");
        if og_image.is_none() && (prop == "og:image" || prop == "twitter:image") {
            og_image = base.join(content.trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https"));
        }
        if m.attr("http-equiv").is_some_and(|h| h.eq_ignore_ascii_case("refresh")) {
            refresh = refresh_target(base, content);
        }
    }
    Media { images, og_image, refresh, feeds: feeds(doc, base) }
}

/// Feed RSS o Atom dichiarati (link rel="alternate"), al più 3.
pub(super) fn feeds(doc: &Html, base: &Url) -> Vec<Url> {
    doc.select(&SEL_ALT)
        .filter(|l| l.attr("type").is_some_and(|t| t.contains("rss") || t.contains("atom")))
        .filter_map(|l| base.join(l.attr("href")?.trim()).ok())
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .take(3)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn immagini_rinvio_feed() {
        let html = r#"<html><head><meta property="og:image" content="/img/copertina.jpg">
            <meta http-equiv="refresh" content="0; url=/nuova-pagina">
            <link rel="alternate" type="application/rss+xml" href="/feed.xml"></head><body>
            <figure><img src="/foto/colosseo.jpg"><figcaption>Il Colosseo al tramonto<style>.mw-parser-output .x{display:flex}</style></figcaption></figure>
            <img src="/logo.png" alt="Logo del sito"><img src="/foto/piccola.jpg" alt="minuscola" width="40">
            <img src="/foto/foro.webp" alt="Il Foro Romano"></body></html>"#;
        let base = Url::parse("https://esempio.it/a/").unwrap();
        let m = extract(&Html::parse_document(html), &base);
        let alts: Vec<&str> = m.images.iter().map(|i| i.alt.as_str()).collect();
        assert_eq!(alts, vec!["Il Colosseo al tramonto", "Il Foro Romano"]);
        assert_eq!(m.og_image.unwrap().as_str(), "https://esempio.it/img/copertina.jpg");
        assert_eq!(m.refresh.unwrap().as_str(), "https://esempio.it/nuova-pagina");
        assert_eq!(m.feeds[0].as_str(), "https://esempio.it/feed.xml");
    }

    #[test]
    fn immagini_senza_descrizione_per_la_ricerca_per_contenuto() {
        let html = r#"<html><body><img src="/foto/mare.jpg"><img src="/foto/foro.webp" alt="Il Foro Romano">
            <img src="/foto/mare.jpg" alt=""><img src="/foto/icona.jpg" width="20"></body></html>"#;
        let base = Url::parse("https://esempio.it/").unwrap();
        // Spente (predefinito): solo le immagini descritte, come sempre.
        let m = extract(&Html::parse_document(html), &base);
        assert_eq!(m.images.len(), 1);
        // Accese: anche quelle senza descrizione, dopo quelle descritte e senza doppioni.
        let mut cfg = crate::config::Config::default();
        cfg.images.enabled = true;
        let _scope = crate::config::scoped(std::sync::Arc::new(cfg));
        let m = extract(&Html::parse_document(html), &base);
        let got: Vec<(&str, &str)> = m.images.iter().map(|i| (i.url.as_str(), i.alt.as_str())).collect();
        assert_eq!(got, vec![("https://esempio.it/foto/foro.webp", "Il Foro Romano"), ("https://esempio.it/foto/mare.jpg", "")]);
    }
}
