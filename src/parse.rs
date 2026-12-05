//! Estrazione da una pagina HTML: titolo, descrizione, intestazioni, testo
//! principale (senza menu, piè di pagina e simili), link con il loro testo, lingua.

use crate::text::iso3_to_2;
use crate::urlnorm;
use ego_tree::NodeRef;
use scraper::{ElementRef, Html, Node, Selector};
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
}

const MAX_BODY_CHARS: usize = 100_000;
const MAX_LINKS: usize = 1500;

/// Elementi il cui contenuto non è testo della pagina.
const SKIP_TAGS: &[&str] = &[
    "script", "style", "noscript", "template", "svg", "math", "nav", "footer", "header",
    "aside", "form", "iframe", "select", "button", "canvas", "object", "embed", "head",
    "dialog", "menu",
];

/// Elementi di blocco: separano il testo con un a capo.
const BLOCK_TAGS: &[&str] = &[
    "p", "div", "section", "article", "main", "li", "ul", "ol", "dl", "dt", "dd", "table",
    "tr", "td", "th", "h1", "h2", "h3", "h4", "h5", "h6", "pre", "blockquote", "br", "hr",
    "figure", "figcaption", "caption", "address", "details", "summary",
];

/// Classi o id che indicano contorno della pagina, non contenuto.
const BOILERPLATE: &[&str] = &[
    "cookie", "cookies", "navbar", "nav", "breadcrumb", "breadcrumbs", "sidebar", "footer",
    "menu", "share", "social", "banner", "advert", "ads", "popup", "modal", "navbox",
    "editsection", "noprint", "skip", "toc",
];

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

pub fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_boilerplate(e: &scraper::node::Element) -> bool {
    if e.attr("hidden").is_some() || e.attr("aria-hidden") == Some("true") {
        return true;
    }
    if matches!(e.attr("role"), Some("navigation" | "banner" | "contentinfo" | "complementary")) {
        return true;
    }
    let check = |v: &str| {
        v.split_whitespace().any(|cls| {
            let cls = cls.to_ascii_lowercase();
            BOILERPLATE.contains(&cls.as_str())
                || cls.split(['-', '_']).any(|part| BOILERPLATE.contains(&part))
        })
    };
    e.attr("class").is_some_and(check) || e.attr("id").is_some_and(check)
}

/// Testo visibile del sottoalbero, con visita iterativa (niente ricorsione:
/// alcune pagine hanno annidamenti profondissimi).
fn extract_text(root: NodeRef<'_, Node>, skip_boilerplate: bool) -> String {
    enum Step<'a> {
        Enter(NodeRef<'a, Node>),
        Newline,
    }
    let mut out = String::new();
    let mut stack = vec![Step::Enter(root)];
    while let Some(step) = stack.pop() {
        match step {
            Step::Newline => out.push('\n'),
            Step::Enter(node) => match node.value() {
                Node::Text(t) => out.push_str(t),
                Node::Element(e) => {
                    let name = e.name();
                    if SKIP_TAGS.contains(&name) || (skip_boilerplate && is_boilerplate(e)) {
                        continue;
                    }
                    let block = BLOCK_TAGS.contains(&name);
                    if block {
                        out.push('\n');
                        stack.push(Step::Newline);
                    }
                    let children: Vec<_> = node.children().collect();
                    for c in children.into_iter().rev() {
                        stack.push(Step::Enter(c));
                    }
                }
                Node::Document | Node::Fragment => {
                    let children: Vec<_> = node.children().collect();
                    for c in children.into_iter().rev() {
                        stack.push(Step::Enter(c));
                    }
                }
                _ => {}
            },
        }
        if out.len() > MAX_BODY_CHARS * 4 {
            break;
        }
    }
    let mut text = String::new();
    for line in out.lines() {
        let line = collapse(line);
        if !line.is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&line);
        }
    }
    if text.chars().count() > MAX_BODY_CHARS {
        text = text.chars().take(MAX_BODY_CHARS).collect();
    }
    text
}

fn robots_flags(content: &str) -> (bool, bool) {
    let c = content.to_ascii_lowercase();
    let none = c.contains("none");
    (none || c.contains("noindex"), none || c.contains("nofollow"))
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
    for a in doc.select(&SEL_A) {
        if links.len() >= MAX_LINKS {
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
    if published.is_none() || modified.is_none() {
        for s in doc.select(&SEL_LDJSON).take(5) {
            let txt: String = s.text().collect();
            published = published.or_else(|| json_date(&txt, "\"datePublished\""));
            modified = modified.or_else(|| json_date(&txt, "\"dateModified\""));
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
    let detected = whatlang::detect(&sample);
    let lang = match &detected {
        Some(i) if i.is_reliable() => iso3_to_2(i.lang().code()).to_string(),
        _ => html_lang
            .or_else(|| detected.map(|i| iso3_to_2(i.lang().code()).to_string()))
            .unwrap_or_default(),
    };

    Parsed { title, description, headings, body, lang, links, noindex, nofollow, canonical, published }
}

/// Legge una data in formato ISO 8601 / RFC 3339 o RFC 2822; scarta le date
/// impossibili (prima del 1995 o nel futuro).
pub fn parse_date(s: &str) -> Option<i64> {
    use chrono::{DateTime, NaiveDate, NaiveDateTime};
    let s = s.trim();
    if s.len() < 8 {
        return None;
    }
    let ts = DateTime::parse_from_rfc3339(s)
        .map(|d| d.timestamp())
        .or_else(|_| DateTime::parse_from_rfc2822(s).map(|d| d.timestamp()))
        .or_else(|_| DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%z").map(|d| d.timestamp()))
        .or_else(|_| DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f%z").map(|d| d.timestamp()))
        .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").map(|d| d.and_utc().timestamp()))
        .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").map(|d| d.and_utc().timestamp()))
        .or_else(|_| {
            NaiveDate::parse_from_str(s.get(..10).unwrap_or(s), "%Y-%m-%d")
                .map(|d| d.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp())
        })
        .ok()?;
    let now = chrono::Utc::now().timestamp();
    (ts > 788_918_400 && ts < now + 86_400).then_some(ts)
}

/// Cerca `"chiave": "valore"` in un blocco JSON-LD senza interpretarlo tutto
/// (molti siti pubblicano JSON-LD non valido).
fn json_date(txt: &str, key: &str) -> Option<i64> {
    let i = txt.find(key)?;
    let rest = &txt[i + key.len()..];
    let rest = rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let end = rest.find('"')?;
    parse_date(&rest[..end])
}

/// Decodifica i byte della pagina: charset dell'header, poi `<meta charset>`, poi UTF-8.
pub fn decode(bytes: &[u8], content_type: &str) -> String {
    let from_label = |label: &str| encoding_rs::Encoding::for_label(label.trim().as_bytes());
    let header = content_type
        .split(';')
        .find_map(|p| p.trim().strip_prefix("charset="))
        .map(|s| s.trim_matches(['"', '\'']))
        .and_then(from_label);
    let enc = header.or_else(|| {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_ascii_lowercase();
        let i = head.find("charset=")?;
        let rest = head[i + 8..].trim_start_matches(['"', '\'']);
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or(rest.len());
        from_label(&rest[..end])
    });
    let enc = enc.unwrap_or(encoding_rs::UTF_8);
    enc.decode(bytes).0.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn date() {
        assert_eq!(parse_date("2024-03-05T10:00:00Z"), Some(1709632800));
        assert_eq!(parse_date("2024-03-05T11:00:00+01:00"), Some(1709632800));
        assert_eq!(parse_date("2024-03-05"), Some(1709596800));
        assert_eq!(parse_date("Tue, 05 Mar 2024 10:00:00 GMT"), Some(1709632800));
        assert_eq!(parse_date("1970-01-01"), None);
        let html = r#"<html><head><script type="application/ld+json">{"@type":"NewsArticle","datePublished": "2024-03-05T10:00:00Z"}</script></head><body><p>testo</p></body></html>"#;
        let p = parse(html, &Url::parse("https://a.it/").unwrap());
        assert_eq!(p.published, Some(1709632800));
    }

    #[test]
    fn decodifica_latin1() {
        let bytes = b"<meta charset=\"iso-8859-1\"><p>citt\xe0</p>";
        assert!(decode(bytes, "text/html").contains("città"));
    }
}
