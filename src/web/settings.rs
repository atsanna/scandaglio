// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Impostazioni di chi cerca.

use super::layout::{footer, page, simple_header, title};
use super::prefs::Prefs;
use super::util::{esc, lang_options};
use super::state::AppState;
use crate::i18n::L;
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;
use std::sync::Arc;

// ---------------------------------------------------------------- impostazioni

#[derive(Deserialize)]
pub(crate) struct SettingsQuery {
    pub(crate) salvate: Option<String>,
}

/// Scelta della lingua dell'interfaccia: automatica (dal browser) o una dei cataloghi.
fn ui_options(selected: Option<&str>, l: L) -> String {
    let mut o = format!(r#"<option value="">{}</option>"#, esc(l.t("settings.ui_auto")));
    for (code, name) in crate::i18n::available() {
        let sel = if Some(code) == selected { " selected" } else { "" };
        o.push_str(&format!(r#"<option value="{}"{sel} lang="{}">{}</option>"#, esc(code), esc(code), esc(name)));
    }
    o
}

/// Scelta dell'effetto della home: quello del sito o uno degli effetti.
fn effect_field(selected: Option<&str>, l: L) -> String {
    let site = super::prefs::fx_pref(&crate::config::current().ui.home_effect).unwrap_or_else(|| "chart".into());
    let opt = |v: &str, label: &str| {
        let sel = if selected.unwrap_or("") == v { " selected" } else { "" };
        format!(r#"<option value="{}"{sel}>{}</option>"#, esc(v), esc(label))
    };
    let mut o = opt("", &l.f("settings.fx_site", &[("name", &l.t(&format!("settings.fx_{site}")))]));
    for v in super::prefs::EFFECTS {
        o.push_str(&opt(v, l.t(&format!("settings.fx_{v}"))));
    }
    format!(r#"<label for="fx">{}</label><select id="fx" name="fx">{o}</select><span class="hint">{}</span>"#, l.t("settings.fx_label"), l.t("settings.fx_hint"))
}

/// Scelta del tema: quello del sistema, chiaro o scuro.
fn theme_field(selected: Option<&str>, l: L) -> String {
    let opt = |v: &str, key: &str| {
        let sel = if selected.unwrap_or("") == v { " selected" } else { "" };
        format!(r#"<option value="{v}"{sel}>{}</option>"#, esc(l.t(key)))
    };
    format!(
        r#"<label for="th">{}</label><select id="th" name="th">{}{}{}</select><span class="hint">{}</span>"#,
        l.t("settings.theme_label"),
        opt("", "settings.theme_system"),
        opt("light", "settings.theme_light"),
        opt("dark", "settings.theme_dark"),
        l.t("settings.theme_hint")
    )
}

/// Scelta del profilo di ordinamento: quello del sito, nessuno, o uno dei profili.
/// Vuoto se non ci sono profili.
fn profile_field(app: &AppState, selected: Option<&str>, l: L) -> String {
    let list = app.profiles();
    if list.is_empty() {
        return String::new();
    }
    let lang = l.code();
    let cfg = crate::config::current();
    let site = list.iter().find(|p| p.key == cfg.profiles.default.trim()).map(|p| p.label(lang)).unwrap_or(l.t("tools.profile_none"));
    let opt = |v: &str, label: &str| {
        let sel = if selected.unwrap_or("") == v { " selected" } else { "" };
        format!(r#"<option value="{}"{sel}>{}</option>"#, esc(v), esc(label))
    };
    let mut o = opt("", &l.f("settings.profile_site", &[("name", &site)]));
    o.push_str(&opt(crate::profiles::NONE, l.t("tools.profile_none")));
    for p in list.iter() {
        o.push_str(&opt(&p.key, p.label(lang)));
    }
    format!(r#"<label for="pr">{}</label><select id="pr" name="pr">{o}</select><span class="hint">{}</span>"#, l.t("settings.profile"), l.t("settings.profile_hint"))
}

pub(crate) async fn settings(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(sq): Query<SettingsQuery>) -> Html<String> {
    let e = app.engine();
    let prefs = Prefs::from_headers(&headers);
    let l = prefs.l;
    let mut per_page = String::new();
    for n in [10, 20, 30, 50] {
        per_page.push_str(&format!(
            r#"<label><input type="radio" name="n" value="{n}"{}>{n}</label>"#,
            if prefs.per_page == n { " checked" } else { "" }
        ));
    }
    let check = |name: &str, on: bool, key: &str| {
        format!(r#"<label><input type="checkbox" name="{name}" value="1"{}>{}</label>"#, if on { " checked" } else { "" }, l.t(key))
    };
    let saved = if sq.salvate.is_some() { format!(r#"<p class="saved" role="status">{}</p>"#, l.t("settings.saved")) } else { String::new() };
    let t = |k: &str| l.t(k);
    let body = format!(
        r#"{}<div class="wrap doc"><h1>{}</h1>{saved}
<form class="form" action="/impostazioni/salva" method="get">
<h2>{}</h2>
<label for="ui">{}</label><select id="ui" name="ui">{}</select><span class="hint">{}</span>
{}
<h2>{}</h2>
<span><b>{}</b></span><div class="choices">{per_page}</div><span class="hint">{}</span>
<span><b>{}</b></span><div class="choices">{}</div><span class="hint">{}</span>
<label for="lang">{}</label><select id="lang" name="lang">{}</select><span class="hint">{}</span>
{}
<h2>{}</h2>
<span><b>{}</b></span><div class="choices">{}</div><span class="hint">{}</span>
<span><b>SafeSearch</b></span><div class="choices">{}</div><span class="hint">{}</span>
<div class="actions"><button class="btn primary" type="submit">{}</button><a class="btn" href="/">{}</a></div>
</form>
<p class="hint">{}</p></div>{}"#,
        simple_header(l),
        t("nav.settings"),
        t("settings.interface"),
        t("settings.ui_lang"),
        ui_options(prefs.ui.as_deref(), l),
        t("settings.ui_hint"),
        format!("{}{}", theme_field(prefs.theme.as_deref(), l), effect_field(prefs.fx.as_deref(), l)),
        t("settings.results"),
        t("settings.per_page"),
        t("settings.per_page_hint"),
        t("settings.open_where"),
        check("tab", prefs.new_tab, "settings.new_tab"),
        t("settings.new_tab_hint"),
        t("settings.pref_lang"),
        lang_options(&e, prefs.lang.as_deref(), t("settings.no_pref"), l),
        t("settings.pref_lang_hint"),
        profile_field(&app, prefs.profile.as_deref(), l),
        t("settings.search"),
        t("settings.suggest"),
        check("ac", prefs.autocomplete, "settings.suggest_box"),
        t("settings.suggest_hint"),
        check("safe", prefs.safe, "settings.safe_box"),
        t("settings.safe_hint"),
        t("settings.save"),
        t("settings.cancel"),
        t("settings.cookie_note"),
        footer(l)
    );
    page(&title(l, "nav.settings"), &prefs, &body, "")
}

#[derive(Deserialize)]
pub(crate) struct SaveSettings {
    pub(crate) n: Option<usize>,
    pub(crate) tab: Option<String>,
    pub(crate) lang: Option<String>,
    pub(crate) ac: Option<String>,
    pub(crate) safe: Option<String>,
    /// Lingua dell'interfaccia (vuota = automatica).
    pub(crate) ui: Option<String>,
    /// Profilo di ordinamento (vuoto = quello del sito, "-" = nessuno).
    pub(crate) pr: Option<String>,
    /// Effetto della home (vuoto = quello del sito).
    pub(crate) fx: Option<String>,
    /// Tema (vuoto = quello del sistema).
    pub(crate) th: Option<String>,
}

pub(crate) async fn settings_save(Query(s): Query<SaveSettings>) -> Response {
    let prefs = Prefs {
        per_page: match s.n {
            Some(n @ (10 | 20 | 30 | 50)) => n,
            _ => 10,
        },
        new_tab: s.tab.as_deref() == Some("1"),
        lang: s.lang.filter(|l| !l.is_empty() && l.len() <= 8 && l.chars().all(|c| c.is_ascii_alphabetic())),
        autocomplete: s.ac.as_deref() == Some("1"),
        safe: s.safe.as_deref() == Some("1"),
        ui: s.ui.filter(|l| !l.is_empty() && l.len() <= 8 && l.chars().all(|c| c.is_ascii_alphabetic() || c == '-')),
        profile: s.pr.as_deref().and_then(super::prefs::profile_pref),
        fx: s.fx.as_deref().and_then(super::prefs::fx_pref),
        theme: s.th.as_deref().and_then(super::prefs::theme_pref),
        ..Default::default()
    };
    ([(header::SET_COOKIE, prefs.to_cookie())], Redirect::to("/impostazioni?salvate=1")).into_response()
}

#[derive(Deserialize)]
pub(crate) struct Look {
    fx: Option<String>,
    th: Option<String>,
    /// Lingua dell'interfaccia (vuota = automatica, dal browser).
    ui: Option<String>,
}

/// Dal pannellino della home: cambia solo effetto e tema, il resto delle
/// impostazioni resta com'è. Valori vuoti = quelli del sito e del sistema.
pub(crate) async fn look(headers: HeaderMap, Query(q): Query<Look>) -> Response {
    let mut prefs = Prefs::from_headers(&headers);
    if let Some(fx) = q.fx {
        prefs.fx = super::prefs::fx_pref(&fx);
    }
    if let Some(th) = q.th {
        prefs.theme = super::prefs::theme_pref(&th);
    }
    if let Some(ui) = q.ui {
        // Solo una lingua di cui c'è il catalogo; vuota = quella del browser.
        prefs.ui = crate::i18n::available().into_iter().map(|(c, _)| c).find(|c| *c == ui.trim()).map(str::to_string);
    }
    ([(header::SET_COOKIE, prefs.to_cookie())], axum::http::StatusCode::NO_CONTENT).into_response()
}
