// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Estrazione da una pagina HTML: titolo, descrizione, intestazioni, testo
//! principale, link con il loro testo, lingua, data di pubblicazione.

mod dates;
mod decode;
pub mod documents;
mod extract;
mod media;
mod resources;
mod rich;

pub use decode::decode;
pub use media::Image;
pub use rich::Rich;

use crate::text::langid;
use crate::urlnorm;
use dates::{json_date, parse_date};
use extract::{collapse, extract_text};
use scraper::{ElementRef, Html, Selector};
use std::sync::LazyLock;
use url::Url;

pub struct Link {
    pub url: Url,
    pub anchor: String,
    pub nofollow: bool,
}

pub struct Parsed {
    pub title: String,
    pub description: String,
    pub headings: String,
    pub body: String,
    pub lang: String,
    pub links: Vec<Link>,
    pub noindex: bool,
    pub nofollow: bool,
    pub canonical: Option<Url>,
    /// Data di pubblicazione (secondi Unix), se la pagina la dichiara.
    pub published: Option<i64>,
    /// Dati strutturati schema.org per i risultati arricchiti.
    pub rich: Rich,
    /// Immagini con testo alternativo, per la scheda Immagini.
    pub images: Vec<Image>,
    /// Immagine di anteprima dichiarata (og:image).
    pub og_image: Option<Url>,
    /// Rinvio automatico verso un'altra pagina (meta refresh).
    pub refresh: Option<Url>,
    /// Feed RSS o Atom dichiarati.
    pub feeds: Vec<Url>,
    /// Tipo di documento se non è una pagina web (pdf, docx, odt).
    pub filetype: Option<String>,
    /// Risorse caricate dalla pagina (script, immagini, iframe…), per contare i tracker.
    pub resources: Vec<Url>,
}


macro_rules! sel {
    ($name:ident, $s:expr) => {
        static $name: LazyLock<Selector> = LazyLock::new(|| Selector::parse($s).unwrap());
    };
}
sel!(SEL_BASE, "base[href]");
sel!(SEL_TITLE, "title");
sel!(SEL_META, "meta");
sel!(SEL_LINK, "link[rel][href]");
sel!(SEL_A, "a[href]");
sel!(SEL_IMG, "img[alt]");
sel!(SEL_H, "h1, h2, h3");
sel!(SEL_H1, "h1");
sel!(SEL_BODY, "body");
sel!(SEL_LDJSON, r#"script[type="application/ld+json"]"#);
sel!(SEL_ITEMPROP_DATE, r#"[itemprop="datePublished"], [itemprop="dateCreated"]"#);
sel!(SEL_TIME, "article time[datetime], main time[datetime]");

fn robots_flags(content: &str) -> (bool, bool) {
    let c = content.to_ascii_lowercase();
    let none = c.contains("none");
    (none || c.contains("noindex"), none || c.contains("nofollow"))
}

/// Solo i feed RSS o Atom dichiarati da una pagina (per la home dei siti segnalati).
pub fn feed_links(html: &str, url: &Url) -> Vec<Url> {
    let doc = Html::parse_document(html);
    let base = doc.select(&SEL_BASE).next().and_then(|e| e.attr("href")).and_then(|h| url.join(h).ok()).unwrap_or_else(|| url.clone());
    media::feeds(&doc, &base)
}

pub fn parse(html: &str, url: &Url) -> Parsed {
    let doc = Html::parse_document(html);
    let base = doc
        .select(&SEL_BASE)
        .next()
        .and_then(|e| e.attr("href"))
        .and_then(|h| url.join(h).ok())
        .unwrap_or_else(|| url.clone());

    let mut title = doc
        .select(&SEL_TITLE)
        .next()
        .map(|e| collapse(&e.text().collect::<String>()))
        .unwrap_or_default();

    let (mut description, mut og_title, mut og_desc) = (String::new(), String::new(), String::new());
    let (mut published, mut modified): (Option<i64>, Option<i64>) = (None, None);
    let (mut noindex, mut nofollow) = (false, false);
    for m in doc.select(&SEL_META) {
        let name = m.attr("name").or(m.attr("property")).unwrap_or("").to_ascii_lowercase();
        let content = collapse(m.attr("content").unwrap_or(""));
        match name.as_str() {
            "description" => description = content,
            "og:description" => og_desc = content,
            "og:title" => og_title = content,
            "article:published_time" | "date" | "pubdate" | "publishdate" | "publish-date"
            | "dc.date.issued" | "dcterms.created" | "dc.date" | "sailthru.date" => {
                published = published.or(parse_date(&content));
            }
            "article:modified_time" | "og:updated_time" | "last-modified" | "dcterms.modified" => {
                modified = modified.or(parse_date(&content));
            }
            "robots" | "scandagliobot" => {
                let (ni, nf) = robots_flags(&content);
                noindex |= ni;
                nofollow |= nf;
            }
            _ => {}
        }
    }
    if description.is_empty() {
        description = og_desc;
    }

    let mut canonical = None;
    for l in doc.select(&SEL_LINK) {
        let rel = l.attr("rel").unwrap_or("").to_ascii_lowercase();
        if rel.split_whitespace().any(|t| t == "canonical") {
            canonical = l.attr("href").and_then(|h| urlnorm::normalize(&base, h));
            break;
        }
    }

    let mut links = Vec::new();
    let max_links = crate::config::current().crawl.max_links_per_page;
    for a in doc.select(&SEL_A) {
        if links.len() >= max_links {
            break;
        }
        let Some(u) = a.attr("href").and_then(|h| urlnorm::normalize(&base, h)) else {
            continue;
        };
        let rel = a.attr("rel").unwrap_or("").to_ascii_lowercase();
        let nf = rel.split_whitespace().any(|t| matches!(t, "nofollow" | "ugc" | "sponsored"));
        let mut anchor = collapse(&a.text().collect::<String>());
        if anchor.is_empty() {
            anchor = a
                .select(&SEL_IMG)
                .next()
                .and_then(|i| i.attr("alt"))
                .map(collapse)
                .or_else(|| a.attr("title").map(collapse))
                .unwrap_or_default();
        }
        if anchor.chars().count() > 120 {
            anchor = anchor.chars().take(120).collect();
        }
        links.push(Link { url: u, anchor, nofollow: nf });
    }

    let headings = doc
        .select(&SEL_H)
        .map(|h| collapse(&h.text().collect::<String>()))
        .filter(|s| !s.is_empty())
        .take(40)
        .collect::<Vec<_>>()
        .join(" · ");

    let body_root = doc.select(&SEL_BODY).next().map(|b| *b).unwrap_or_else(|| doc.tree.root());
    let mut body = extract_text(body_root, true);
    // Se il filtro del contorno ha tolto quasi tutto, la pagina è fatta in modo
    // insolito: meglio il testo intero che niente.
    if body.chars().count() < 200 {
        let full = extract_text(body_root, false);
        if full.chars().count() > body.chars().count() * 2 {
            body = full;
        }
    }

    if title.is_empty() {
        title = if !og_title.is_empty() {
            og_title
        } else {
            doc.select(&SEL_H1).next().map(|h| collapse(&h.text().collect::<String>())).unwrap_or_default()
        };
    }
    if title.chars().count() > 200 {
        title = title.chars().take(200).collect();
    }

    if published.is_none() {
        published = doc
            .select(&SEL_ITEMPROP_DATE)
            .find_map(|e| e.attr("content").or(e.attr("datetime")).and_then(parse_date));
    }
    let ld_blocks: Vec<String> = doc.select(&SEL_LDJSON).take(8).map(|s| s.text().collect()).collect();
    if published.is_none() || modified.is_none() {
        for s in ld_blocks.iter() {
            published = published.or_else(|| json_date(s, "\"datePublished\""));
            modified = modified.or_else(|| json_date(s, "\"dateModified\""));
        }
    }
    if published.is_none() {
        published = doc.select(&SEL_TIME).find_map(|e| e.attr("datetime").and_then(parse_date));
    }
    let published = published.or(modified);

    let root: ElementRef = doc.root_element();
    let html_lang = root
        .attr("lang")
        .or(root.attr("xml:lang"))
        .and_then(|l| l.split(['-', '_']).next())
        .map(|l| l.trim().to_ascii_lowercase())
        .filter(|l| (2..=3).contains(&l.len()) && l.chars().all(|c| c.is_ascii_alphabetic()));
    let sample: String = format!("{title} {}", body.chars().take(5000).collect::<String>());
    // La lingua riconosciuta dal testo, se è sicura; altrimenti quella dichiarata
    // dalla pagina (attributo lang), e solo in mancanza di questa l'ipotesi incerta.
    let detected = langid::detect(&sample);
    let lang = match detected {
        Some(g) if g.reliable => g.lang,
        g => html_lang.or(g.map(|g| g.lang)).unwrap_or_default(),
    };

    let media = media::extract(&doc, &base);
    let resources = resources::extract(&doc, &base);
    Parsed {
        title,
        description,
        headings,
        body,
        lang,
        links,
        noindex,
        nofollow,
        canonical,
        published,
        rich: rich::extract(&ld_blocks),
        images: media.images,
        og_image: media.og_image,
        refresh: media.refresh,
        feeds: media.feeds,
        filetype: None,
        resources,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Siti in ASP.NET (DotNetNuke, SharePoint): tutta la pagina sta in un
    /// unico form, che non va saltato come un modulo; la casella di ricerca sì.
    #[test]
    fn pagina_dentro_un_form() {
        let html = r#"<html><body><form id="Form" action="/" method="post">
            <form><input name="q"><span>Cerca nel sito</span></form>
            <h1>Software per l'edilizia</h1><p>Programmi per architettura e ingegneria, con prova gratuita.</p>
            </form></body></html>"#;
        let p = parse(html, &Url::parse("https://www.esempio.it/").unwrap());
        assert!(p.body.contains("Programmi per architettura"), "{}", p.body);
        let login = r#"<html><body><p>Benvenuti nel nostro sito di prova.</p><form><label>Utente</label><input name="u"></form></body></html>"#;
        let p = parse(login, &Url::parse("https://www.esempio.it/").unwrap());
        assert!(!p.body.contains("Utente"), "{}", p.body);
    }

    #[test]
    fn estrae() {
        let html = r#"<html lang="it"><head><title> Prova  di titolo </title>
            <meta name="description" content="Una descrizione">
            <link rel="canonical" href="/pagina"></head>
            <body><nav><a href="/menu">Menu</a></nav>
            <div class="cookie-banner">Accetta i cookie</div>
            <main><h1>Intestazione</h1><p>Il gatto dorme sul divano rosso del salotto.</p>
            <p>Leggi <a href="https://altro.it/x?utm_source=a">questo articolo</a>.</p></main>
            <footer>Piè di pagina</footer><script>var x=1;</script></body></html>"#;
        let base = Url::parse("https://esempio.it/dir/").unwrap();
        let p = parse(html, &base);
        assert_eq!(p.title, "Prova di titolo");
        assert_eq!(p.description, "Una descrizione");
        assert_eq!(p.canonical.unwrap().as_str(), "https://esempio.it/pagina");
        assert!(p.body.contains("Il gatto dorme"));
        assert!(!p.body.contains("cookie"));
        assert!(!p.body.contains("Piè"));
        assert!(!p.body.contains("var x"));
        assert_eq!(p.lang, "it");
        assert!(p.links.iter().any(|l| l.url.as_str() == "https://altro.it/x" && l.anchor == "questo articolo"));
    }
}
