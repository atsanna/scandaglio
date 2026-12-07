// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Testo visibile di una pagina, senza menu, piè di pagina e altro contorno.

use ego_tree::NodeRef;
use scraper::Node;

/// Caratteri di testo conservati al massimo (crawl.max_text_chars).
fn max_chars() -> usize {
    crate::config::current().crawl.max_text_chars
}

/// Elementi il cui contenuto non è testo della pagina.
pub(crate) const SKIP_TAGS: &[&str] = &[
    "script", "style", "noscript", "template", "svg", "math", "nav", "footer", "header",
    "aside", "form", "iframe", "select", "button", "canvas", "object", "embed", "head",
    "dialog", "menu",
];

/// Elementi di blocco: separano il testo con un a capo.
pub(crate) const BLOCK_TAGS: &[&str] = &[
    "p", "div", "section", "article", "main", "li", "ul", "ol", "dl", "dt", "dd", "table",
    "tr", "td", "th", "h1", "h2", "h3", "h4", "h5", "h6", "pre", "blockquote", "br", "hr",
    "figure", "figcaption", "caption", "address", "details", "summary",
];

/// Classi o id che indicano contorno della pagina, non contenuto.
pub(crate) const BOILERPLATE: &[&str] = &[
    "cookie", "cookies", "navbar", "nav", "breadcrumb", "breadcrumbs", "sidebar", "footer",
    "menu", "share", "social", "banner", "advert", "ads", "popup", "modal", "navbox",
    "editsection", "noprint", "skip", "toc",
];

pub fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn is_boilerplate(e: &scraper::node::Element) -> bool {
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

/// Un form che racchiude la pagina invece di essere un modulo: i siti in
/// ASP.NET (DotNetNuke, SharePoint…) mettono tutto il corpo in un unico
/// `<form>`. Lo si riconosce dal contenuto: titoli o parte principale, che
/// caselle di ricerca e moduli di accesso non hanno.
fn wraps_page(node: NodeRef<'_, Node>) -> bool {
    node.descendants().any(|d| matches!(d.value(), Node::Element(e) if matches!(e.name(), "main" | "article" | "h1" | "h2")))
}

/// Testo visibile del sottoalbero, con visita iterativa (niente ricorsione:
/// alcune pagine hanno annidamenti profondissimi).
pub(crate) fn extract_text(root: NodeRef<'_, Node>, skip_boilerplate: bool) -> String {
    enum Step<'a> {
        Enter(NodeRef<'a, Node>),
        Newline,
    }
    let mut out = String::new();
    let mut stack = vec![Step::Enter(root)];
    let limit = max_chars() * 4;
    while let Some(step) = stack.pop() {
        match step {
            Step::Newline => out.push('\n'),
            Step::Enter(node) => match node.value() {
                Node::Text(t) => out.push_str(t),
                Node::Element(e) => {
                    let name = e.name();
                    let skip = SKIP_TAGS.contains(&name) && !(name == "form" && wraps_page(node));
                    if skip || (skip_boilerplate && is_boilerplate(e)) {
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
        if out.len() > limit {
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
    let max = max_chars();
    if text.chars().count() > max {
        text = text.chars().take(max).collect();
    }
    text
}
