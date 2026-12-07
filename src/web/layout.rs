// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Struttura comune delle pagine: intestazione, moduli di ricerca, piè di pagina.

use super::params::Params;
use super::prefs::Prefs;
use super::util::esc;
use crate::i18n::L;
use axum::response::{Html, IntoResponse, Response};

/// Foglio di stile unico (web/style.css), incluso nell'eseguibile.
pub(crate) const CSS: &str = include_str!("style.css");
/// Completamento nella casella di ricerca e chiusura dei menu (web/common.js).
pub(crate) const COMMON_SCRIPT: &str = concat!("<script>{", include_str!("common.js"), "}</script>");

/// Il logo «Eco»: il piombo dello scandaglio col suo cordino e due archi, come
/// l'eco di un sonar. Classi: lf (piombo), ls (cordino), le (eco).
pub(crate) const BRAND_SVG: &str = r#"<svg viewBox="0 0 32 38" aria-hidden="true"><line class="ls" x1="16" y1="0" x2="16" y2="10"/><path class="lf" d="M12.2 10h7.6l2.7 13.2a3.4 3.4 0 0 1-3.3 4.1h-6.4a3.4 3.4 0 0 1-3.3-4.1z"/><path class="le" d="M7.5 31Q16 35.6 24.5 31"/><path class="le le2" d="M2.5 35Q16 41.5 29.5 35"/></svg>"#;

/// Icona della scheda del browser: il logo su un quadrato blu notte.
pub(crate) const FAVICON_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" rx="14" fill="#0d1f33"/><g transform="translate(13 8) scale(1.19)" stroke-linecap="round"><line x1="16" y1="0" x2="16" y2="10" stroke="#f36cc3" stroke-width="2.4"/><path d="M12.2 10h7.6l2.7 13.2a3.4 3.4 0 0 1-3.3 4.1h-6.4a3.4 3.4 0 0 1-3.3-4.1z" fill="#f36cc3"/><path d="M7.5 31Q16 35.6 24.5 31" fill="none" stroke="#6fa3d6" stroke-width="2.4"/><path d="M2.5 35Q16 41.5 29.5 35" fill="none" stroke="#6fa3d6" stroke-width="2.2" opacity=".6"/></g></svg>"##;

pub(crate) const SEARCH_ICON: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5 21 21"/></svg>"#;

pub(crate) fn brand(l: L) -> String {
    format!(r#"<a class="brand" href="/" aria-label="{}">{BRAND_SVG}Scandaglio</a>"#, esc(l.t("layout.home_label")))
}

/// Pagina completa; il titolo è già tradotto, `lang` è la lingua dell'interfaccia.
pub(crate) fn page(title: &str, prefs: &Prefs, body: &str, script: &str) -> Html<String> {
    Html(format!(
        r#"<!DOCTYPE html><html lang="{}"{}><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="{}">
<link rel="icon" type="image/svg+xml" href="/favicon.svg">
<title>{}</title><style>{CSS}</style></head><body data-ac="{}">{body}{COMMON_SCRIPT}{script}</body></html>"#,
        prefs.l.code(),
        // Tema scelto nelle impostazioni: chiaro o scuro fisso, altrimenti quello del sistema.
        prefs.theme.as_deref().map(|t| format!(r#" style="color-scheme:{t}" data-theme="{t}""#)).unwrap_or_default(),
        prefs.theme.as_deref().unwrap_or("light dark"),
        esc(title),
        if prefs.autocomplete { "1" } else { "0" }
    ))
}

/// Titolo della scheda del browser: "Impostazioni · Scandaglio".
pub(crate) fn title(l: L, key: &str) -> String {
    format!("{} · Scandaglio", l.t(key))
}

pub(crate) fn search_form(p: &Params, autofocus: bool, extra: &str, l: L) -> String {
    let mut hidden = String::new();
    if let Some(t) = p.t() {
        hidden.push_str(&format!(r#"<input type="hidden" name="t" value="{t}">"#));
    }
    if let Some(lr) = p.lr() {
        hidden.push_str(&format!(r#"<input type="hidden" name="lr" value="{}">"#, esc(lr)));
    }
    if p.verbatim() {
        hidden.push_str(r#"<input type="hidden" name="v" value="1">"#);
    }
    // Una nuova ricerca resta nella scheda in cui si è (Immagini, Notizie, Video)
    // e col profilo dell'indirizzo, come i link dei filtri (Params::url).
    if let Some(tab) = p.tab() {
        hidden.push_str(&format!(r#"<input type="hidden" name="tab" value="{tab}">"#));
    }
    if let Some(pr) = p.pr() {
        hidden.push_str(&format!(r#"<input type="hidden" name="pr" value="{}">"#, esc(if pr.is_empty() { crate::profiles::NONE } else { pr })));
    }
    let (ph, go) = (esc(l.t("layout.search_web")), esc(l.t("layout.search")));
    format!(
        r#"<form action="/search" method="get" role="search"><div class="search">
<input id="q" name="q" type="search" value="{}" aria-label="{ph}" placeholder="{ph}" autocomplete="off" spellcheck="false" enterkeyhint="search"{}>
<button type="submit" aria-label="{go}">{SEARCH_ICON}<span>{go}</span></button></div>{hidden}{extra}</form>"#,
        esc(&p.q()),
        if autofocus { " autofocus" } else { "" }
    )
}

pub(crate) fn footer(l: L) -> String {
    footer_with(l, false)
}

/// Piè di pagina di tutte le pagine, come quello della home: privacy, come sono
/// ordinati i risultati, segnalazioni, API, impostazioni; nella home anche
/// «Aspetto», che apre il pannellino (`look`).
pub(crate) fn footer_with(l: L, look: bool) -> String {
    let aspect = if look {
        format!(r#"<button class="lookbtn" type="button" aria-expanded="false" aria-controls="look">{}</button>"#, esc(l.t("home.look_btn")))
    } else {
        String::new()
    };
    format!(
        r#"<footer class="lf"><a href="/aiuto#privacy">{}</a><a href="/aiuto">{}</a><a href="/stats">{}</a><span class="mid"><a href="/aiuto#ranking">{}</a></span><a href="/segnala">{}</a><a href="/api/search?q={}">API</a><a href="{source}" rel="noopener">{source_label}</a><a href="/impostazioni">{}</a>{aspect}{copy}</footer>"#,
        esc(l.t("layout.no_tracking")),
        esc(l.t("nav.help")),
        esc(l.t("nav.stats")),
        esc(l.t("help.ranking")),
        esc(l.t("nav.report")),
        super::util::enc(l.t("layout.api_example")),
        esc(l.t("nav.settings")),
        source = esc(&source_url()),
        copy = {
            let c = crate::config::current().ui.copyright.trim().to_string();
            if c.is_empty() { String::new() } else { format!(r#"<span class="copy">{}</span>"#, esc(&c)) }
        },
        source_label = esc(l.t("license.footer")),
    )
}

/// Dove si trova il codice sorgente (AGPL, sezione 13): server.source_url, o la pagina /licenza.
pub(crate) fn source_url() -> String {
    let u = crate::config::current().server.source_url.trim().to_string();
    if u.starts_with("https://") || u.starts_with("http://") { u } else { "/licenza".into() }
}

pub(crate) fn header(p: &Params, tools: &str, l: L) -> String {
    format!(
        r#"<header class="top"><div class="wrap">{}<div class="qcol">{}{tools}</div></div></header>"#,
        brand(l),
        search_form(p, false, "", l)
    )
}

/// Ingranaggio delle impostazioni (in alto a destra, come nella home).
pub(crate) const GEAR_SVG: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="3.2"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"/></svg>"#;

/// Link di servizio in alto a destra, come nella home: guida, ricerca avanzata,
/// mappe e modalità AI se accese, impostazioni.
pub(crate) fn top_links(l: L) -> String {
    let cfg = crate::config::current();
    let mut h = format!(r#"<a class="hide-s" href="/aiuto">{}</a><a class="hide-s" href="/avanzata">{}</a>"#, esc(l.t("nav.help")), esc(l.t("nav.advanced")));
    if cfg.maps.enabled {
        h.push_str(&format!(r#"<a href="/mappe">{}</a>"#, esc(l.t("tabs.maps"))));
    }
    if cfg.ai.enabled {
        h.push_str(&format!(r#"<a href="/modalita-ai">{}</a>"#, esc(l.t("tabs.ai_mode"))));
    }
    h.push_str(&format!(r#"<a class="gear" href="/impostazioni" title="{t}" aria-label="{t}">{GEAR_SVG}</a>"#, t = esc(l.t("nav.settings"))));
    h
}

/// Testata delle pagine di servizio (guida, statistiche, impostazioni…): logo,
/// ricerca a pillola e link di servizio, nello stile della home.
pub(crate) fn simple_header(l: L) -> String {
    format!(
        r#"<header class="slim"><div class="wrap">{}{}<nav class="links" aria-label="{}">{}</nav></div></header>"#,
        brand(l),
        search_form(&Params::default(), false, "", l),
        esc(l.t("tabs.label")),
        top_links(l)
    )
}

/// Menu con le pagine di servizio, a destra nella barra Strumenti.
pub(crate) fn more_menu(l: L) -> String {
    format!(
        r#"<span class="sp"></span><details class="dd right"><summary>{}</summary><div class="menu"><a href="/avanzata">{}</a><a href="/impostazioni">{}</a><a href="/aiuto">{}</a><a href="/stats">{}</a></div></details>"#,
        l.t("nav.more"),
        l.t("nav.advanced"),
        l.t("nav.settings"),
        l.t("nav.help"),
        l.t("nav.stats")
    )
}

pub(crate) fn error_page(prefs: &Prefs, msg: &str) -> Response {
    let l = prefs.l;
    let body = format!(
        r#"{}<div class="wrap doc"><h1>{}</h1><p>{}</p><p><a href="/">{}</a></p></div>{}"#,
        simple_header(l),
        l.t("error.title"),
        esc(msg),
        l.t("error.back"),
        footer(l)
    );
    page(&title(l, "error.page"), prefs, &body, "").into_response()
}
