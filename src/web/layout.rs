//! Struttura comune delle pagine: intestazione, moduli di ricerca, piè di pagina.

use super::params::Params;
use super::prefs::Prefs;
use super::util::esc;
use axum::response::{Html, IntoResponse, Response};

/// Foglio di stile unico (web/style.css), incluso nell'eseguibile.
pub(crate) const CSS: &str = include_str!("style.css");
/// Completamento nella casella di ricerca e chiusura dei menu (web/common.js).
pub(crate) const COMMON_SCRIPT: &str = concat!("<script>{", include_str!("common.js"), "}</script>");

pub(crate) const BRAND_SVG: &str = r#"<svg viewBox="0 0 20 32" aria-hidden="true"><line class="cord" x1="10" y1="0" x2="10" y2="13"/><path class="bob" d="M6 13h8l3 15a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4z"/></svg>"#;

pub(crate) const SEARCH_ICON: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5 21 21"/></svg>"#;

pub(crate) fn brand() -> String {
    format!(r#"<a class="brand" href="/" aria-label="Scandaglio, pagina iniziale">{BRAND_SVG}Scandaglio</a>"#)
}

pub(crate) fn page(title: &str, prefs: &Prefs, body: &str, script: &str) -> Html<String> {
    Html(format!(
        r#"<!DOCTYPE html><html lang="it"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>{}</title><style>{CSS}</style></head><body data-ac="{}">{body}{COMMON_SCRIPT}{script}</body></html>"#,
        esc(title),
        if prefs.autocomplete { "1" } else { "0" }
    ))
}

pub(crate) fn search_form(p: &Params, autofocus: bool, extra: &str) -> String {
    let mut hidden = String::new();
    if let Some(t) = p.t() {
        hidden.push_str(&format!(r#"<input type="hidden" name="t" value="{t}">"#));
    }
    if let Some(l) = p.lr() {
        hidden.push_str(&format!(r#"<input type="hidden" name="lr" value="{}">"#, esc(l)));
    }
    if p.verbatim() {
        hidden.push_str(r#"<input type="hidden" name="v" value="1">"#);
    }
    format!(
        r#"<form action="/search" method="get" role="search"><div class="search">
<input id="q" name="q" type="search" value="{}" aria-label="Cerca nel web" placeholder="Cerca nel web" autocomplete="off" spellcheck="false" enterkeyhint="search"{}>
<button type="submit" aria-label="Cerca">{SEARCH_ICON}<span>Cerca</span></button></div>{hidden}{extra}</form>"#,
        esc(&p.q()),
        if autofocus { " autofocus" } else { "" }
    )
}

pub(crate) fn footer() -> String {
    r#"<footer><div class="wrap"><a href="/">Scandaglio</a><a href="/aiuto">Come cercare</a><a href="/avanzata">Ricerca avanzata</a><a href="/impostazioni">Impostazioni</a><a href="/stats">Statistiche dell'indice</a><a href="/segnala">Segnala un sito</a><a href="/api/search?q=esempio">API JSON</a><span>Nessun tracciamento, nessuna risorsa esterna</span></div></footer>"#.to_string()
}

pub(crate) fn header(p: &Params, tools: &str) -> String {
    format!(
        r#"<header class="top"><div class="wrap">{}<div class="qcol">{}{tools}</div></div></header>"#,
        brand(),
        search_form(p, false, "")
    )
}

pub(crate) fn simple_header() -> String {
    header(&Params::default(), &format!(r#"<nav class="tools">{MORE_MENU}</nav>"#))
}

/// Menu con le pagine di servizio, a destra nella barra Strumenti.
pub(crate) const MORE_MENU: &str = r#"<span class="sp"></span><details class="dd right"><summary>Altro</summary><div class="menu"><a href="/avanzata">Ricerca avanzata</a><a href="/impostazioni">Impostazioni</a><a href="/aiuto">Come cercare</a><a href="/stats">Statistiche dell'indice</a></div></details>"#;

pub(crate) fn error_page(prefs: &Prefs, msg: &str) -> Response {
    let body = format!(
        r#"{}<div class="wrap doc"><h1>Qualcosa è andato storto</h1><p>{}</p><p><a href="/">Torna alla pagina iniziale</a></p></div>{}"#,
        simple_header(),
        esc(msg),
        footer()
    );
    page("Errore · Scandaglio", prefs, &body, "").into_response()
}
