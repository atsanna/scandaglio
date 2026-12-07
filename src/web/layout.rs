// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Common page structure: header, search forms, footer.

use super::params::Params;
use super::prefs::Prefs;
use super::util::esc;
use crate::i18n::L;
use axum::response::{Html, IntoResponse, Response};

/// Single stylesheet (web/style.css), embedded in the executable.
pub(crate) const CSS: &str = include_str!("style.css");
/// Autocompletion in the search box and closing of menus (web/common.js).
pub(crate) const COMMON_SCRIPT: &str = concat!("<script>{", include_str!("common.js"), "}</script>");

/// The «Echo» logo: the sounding lead with its line and two arcs, like the
/// echo of a sonar. Classes: lf (lead), ls (line), le (echo).
pub(crate) const BRAND_SVG: &str = r#"<svg viewBox="0 0 32 38" aria-hidden="true"><line class="ls" x1="16" y1="0" x2="16" y2="10"/><path class="lf" d="M12.2 10h7.6l2.7 13.2a3.4 3.4 0 0 1-3.3 4.1h-6.4a3.4 3.4 0 0 1-3.3-4.1z"/><path class="le" d="M7.5 31Q16 35.6 24.5 31"/><path class="le le2" d="M2.5 35Q16 41.5 29.5 35"/></svg>"#;

/// Browser tab icon: the logo on a midnight-blue square.
pub(crate) const FAVICON_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" rx="14" fill="#0d1f33"/><g transform="translate(13 8) scale(1.19)" stroke-linecap="round"><line x1="16" y1="0" x2="16" y2="10" stroke="#f36cc3" stroke-width="2.4"/><path d="M12.2 10h7.6l2.7 13.2a3.4 3.4 0 0 1-3.3 4.1h-6.4a3.4 3.4 0 0 1-3.3-4.1z" fill="#f36cc3"/><path d="M7.5 31Q16 35.6 24.5 31" fill="none" stroke="#6fa3d6" stroke-width="2.4"/><path d="M2.5 35Q16 41.5 29.5 35" fill="none" stroke="#6fa3d6" stroke-width="2.2" opacity=".6"/></g></svg>"##;

pub(crate) const SEARCH_ICON: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5 21 21"/></svg>"#;

pub(crate) fn brand(l: L) -> String {
    format!(r#"<a class="brand" href="/" aria-label="{}">{BRAND_SVG}Scandaglio</a>"#, esc(l.t("layout.home_label")))
}

/// Complete page; the title is already translated, `lang` is the interface language.
pub(crate) fn page(title: &str, prefs: &Prefs, body: &str, script: &str) -> Html<String> {
    Html(format!(
        r#"<!DOCTYPE html><html lang="{}"{}><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="{}">
<link rel="icon" type="image/svg+xml" href="/favicon.svg">
<title>{}</title><style>{CSS}</style></head><body data-ac="{}">{body}{COMMON_SCRIPT}{script}</body></html>"#,
        prefs.l.code(),
        // Theme chosen in the settings: fixed light or dark, otherwise the system's one.
        prefs.theme.as_deref().map(|t| format!(r#" style="color-scheme:{t}" data-theme="{t}""#)).unwrap_or_default(),
        prefs.theme.as_deref().unwrap_or("light dark"),
        esc(title),
        if prefs.autocomplete { "1" } else { "0" }
    ))
}

/// Browser tab title: "Settings · Scandaglio".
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
    // A new search stays in the current tab (Images, News, Video)
    // and keeps the address's profile, like the filter links (Params::url).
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

/// Footer of all pages, like the home page's: privacy, how results are
/// ranked, suggestions, API, settings; on the home page also
/// «Appearance», which opens the small panel (`look`).
pub(crate) fn footer_with(l: L, look: bool) -> String {
    let aspect = if look {
        format!(r#"<button class="lookbtn" type="button" aria-expanded="false" aria-controls="look">{}</button>"#, esc(l.t("home.look_btn")))
    } else {
        String::new()
    };
    format!(
        r#"<footer class="lf"><a href="/help#privacy">{}</a><a href="/help">{}</a><a href="/stats">{}</a><span class="mid"><a href="/help#ranking">{}</a></span><a href="/report">{}</a><a href="/api/search?q={}">API</a><a href="{source}" rel="noopener">{source_label}</a><a href="/settings">{}</a>{aspect}{copy}</footer>"#,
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
            let ver = format!(r#"<span class="ver">ver. {}</span>"#, env!("CARGO_PKG_VERSION"));
            if c.is_empty() { ver } else { format!(r#"<span class="copy">{}</span>{ver}"#, esc(&c)) }
        },
        source_label = esc(l.t("license.footer")),
    )
}

/// Where the source code is (AGPL, section 13): server.source_url, or the /license page.
pub(crate) fn source_url() -> String {
    let u = crate::config::current().server.source_url.trim().to_string();
    if u.starts_with("https://") || u.starts_with("http://") { u } else { "/license".into() }
}

/// Header of the results pages; at the top right the gear opens the «Appearance»
/// panel (theme and language), as on the home page. Pages using it add LOOK_SCRIPT.
pub(crate) fn header(p: &Params, tools: &str, prefs: &Prefs) -> String {
    let l = prefs.l;
    format!(
        r#"<header class="top"><div class="wrap">{}<div class="qcol">{}{tools}</div><div class="tops"><button class="lookbtn gearbtn" type="button" aria-expanded="false" aria-controls="look" title="{t}" aria-label="{t}">{GEAR_SVG}</button>{}</div></div></header>"#,
        brand(l),
        search_form(p, false, "", l),
        look_panel(prefs, false),
        t = esc(l.t("home.look_page")),
    )
}

/// Small «Appearance» panel (`look`): theme and interface language, plus the
/// background effect on the home page; changed on the fly by home_look.js.
pub(crate) fn look_panel(prefs: &Prefs, effects: bool) -> String {
    let l = prefs.l;
    let current = prefs.effect();
    let fx: String = if !effects { String::new() } else { super::prefs::EFFECTS
        .iter()
        .map(|v| {
            format!(
                r#"<label><b><input type="radio" name="lfx" value="{v}"{}> {}</b><span>{}</span></label>"#,
                if *v == current { " checked" } else { "" },
                esc(l.t(&format!("settings.fx_{v}"))),
                esc(l.t(&format!("settings.fx_{v}_d")))
            )
        })
        .collect() };
    let th = prefs.theme.as_deref().unwrap_or("");
    // Interface language: automatic (from the browser) or one of the catalogs, each with its own name.
    let cur = prefs.ui.as_deref().unwrap_or("");
    let mut langs = format!(r#"<option value=""{}>{}</option>"#, if cur.is_empty() { " selected" } else { "" }, esc(l.t("settings.ui_auto")));
    for (code, name) in crate::i18n::available() {
        langs.push_str(&format!(r#"<option value="{c}" lang="{c}"{}>{}</option>"#, if code == cur { " selected" } else { "" }, esc(name), c = esc(code)));
    }
    let theme: String = [("", "settings.theme_system"), ("light", "settings.theme_light"), ("dark", "settings.theme_dark")]
        .iter()
        .map(|(v, k)| format!(r#"<label><input type="radio" name="lth" value="{v}"{}> {}</label>"#, if *v == th { " checked" } else { "" }, esc(l.t(k))))
        .collect();
    let title = if effects { "home.look_title" } else { "home.look_page" };
    let fx_block = if effects { format!(r#"<p class="lk-h">{}</p><div class="lk-fx">{fx}</div>"#, esc(l.t("home.look_fx"))) } else { String::new() };
    format!(
        r#"<div class="look" id="look" role="dialog" aria-label="{}" hidden><div class="lk-top"><h3>{}</h3><button class="lk-x" type="button" aria-label="×">×</button></div>
{fx_block}<div class="lk-row"><div><p class="lk-h">{}</p><div class="lk-th">{theme}</div></div><div><p class="lk-h"><label for="lui">{}</label></p><select id="lui" name="lui">{langs}</select></div></div><p class="lk-more"><a href="/settings">{}</a></p></div>"#,
        esc(l.t(title)),
        esc(l.t(title)),
        esc(l.t("home.look_theme")),
        esc(l.t("settings.ui_lang")),
        esc(l.t("home.look_more")),
    )
}

/// Script of the «Appearance» panel, for the pages that have it.
pub(crate) const LOOK_SCRIPT: &str = concat!("<script>{", include_str!("home_look.js"), "}</script>");

/// GitHub mark (Octicons, MIT), for the link to the source code.
pub(crate) const GITHUB_SVG: &str = r#"<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0 0 16 8c0-4.42-3.58-8-8-8z"/></svg>"#;

/// Link with the GitHub mark to the source code, when server.source_url is on GitHub.
pub(crate) fn github_link(l: L) -> String {
    let u = source_url();
    if !u.starts_with("https://github.com/") {
        return String::new();
    }
    format!(r#"<a class="gh" href="{u}" rel="noopener" title="{t}" aria-label="{t}">{GITHUB_SVG}</a>"#, u = esc(&u), t = esc(l.t("license.footer")))
}

/// Settings gear (top right, as on the home page).
pub(crate) const GEAR_SVG: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="3.2"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"/></svg>"#;

/// Utility links at the top right, as on the home page: help, advanced search,
/// maps and AI mode if enabled, settings.
pub(crate) fn top_links(l: L) -> String {
    let cfg = crate::config::current();
    let mut h = format!(r#"<a class="hide-s" href="/help">{}</a><a class="hide-s" href="/advanced">{}</a>"#, esc(l.t("nav.help")), esc(l.t("nav.advanced")));
    if cfg.maps.enabled {
        h.push_str(&format!(r#"<a href="/maps">{}</a>"#, esc(l.t("tabs.maps"))));
    }
    if cfg.ai.enabled {
        h.push_str(&format!(r#"<a href="/ai-mode">{}</a>"#, esc(l.t("tabs.ai_mode"))));
    }
    h.push_str(&format!(r#"<a class="gear" href="/settings" title="{t}" aria-label="{t}">{GEAR_SVG}</a>"#, t = esc(l.t("nav.settings"))));
    h
}

/// Header of the utility pages (help, statistics, settings…): logo,
/// pill-shaped search and utility links, in the style of the home page.
pub(crate) fn simple_header(l: L) -> String {
    format!(
        r#"<header class="slim"><div class="wrap">{}{}<nav class="links" aria-label="{}">{}</nav></div></header>"#,
        brand(l),
        search_form(&Params::default(), false, "", l),
        esc(l.t("tabs.label")),
        top_links(l)
    )
}

/// Menu with the utility pages, on the right of the Tools bar.
pub(crate) fn more_menu(l: L) -> String {
    format!(
        r#"<span class="sp"></span><details class="dd right"><summary>{}</summary><div class="menu"><a href="/advanced">{}</a><a href="/settings">{}</a><a href="/help">{}</a><a href="/stats">{}</a></div></details>"#,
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
