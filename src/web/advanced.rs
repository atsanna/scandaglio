// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Ricerca avanzata: un modulo che compone la query con gli operatori.

use super::layout::{footer, page, simple_header, title};
use super::params::{Params, PERIODS};
use super::prefs::Prefs;
use super::util::{fmt_int_l, lang_options};
use super::state::AppState;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, Redirect};
use serde::Deserialize;
use std::sync::Arc;

// ---------------------------------------------------------------- ricerca avanzata

#[derive(Deserialize, Default)]
pub(crate) struct Advanced {
    pub(crate) tutte: Option<String>,
    pub(crate) esatta: Option<String>,
    pub(crate) qualsiasi: Option<String>,
    pub(crate) nessuna: Option<String>,
    pub(crate) sito: Option<String>,
    pub(crate) dove: Option<String>,
    pub(crate) lr: Option<String>,
    pub(crate) t: Option<String>,
}

pub(crate) async fn advanced(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Html<String> {
    let e = app.engine();
    let prefs = Prefs::from_headers(&headers);
    let l = prefs.l;
    let mut periods = format!(r#"<option value="">{}</option>"#, l.t("advanced.any_time"));
    for (k, key, _) in PERIODS {
        periods.push_str(&format!(r#"<option value="{k}">{}</option>"#, l.t(key)));
    }
    // Etichetta e suggerimento di ogni campo: advanced.<id> e advanced.<id>_hint (HTML).
    let field = |id: &str| {
        let (label, hint) = (l.t(&format!("advanced.{id}")), l.t(&format!("advanced.{id}_hint")));
        format!(r#"<label for="{id}">{label}</label><input type="text" id="{id}" name="{id}" autocomplete="off"><span class="hint">{hint}</span>"#)
    };
    let mut where_opts = String::new();
    for (v, key) in [("", "advanced.where_any"), ("title", "advanced.where_title"), ("text", "advanced.where_text"), ("url", "advanced.where_url")] {
        where_opts.push_str(&format!(r#"<option value="{v}">{}</option>"#, l.t(key)));
    }
    let s = e.stats();
    let dated = l.f("advanced.date_hint", &[("dated", &fmt_int_l(s.dated, l)), ("total", &fmt_int_l(s.docs, l))]);
    let body = format!(
        r#"{}<div class="wrap doc"><h1>{}</h1>
<form class="form" action="/avanzata/cerca" method="get">
<h2>{}</h2>
{}{}{}{}
<h2>{}</h2>
<label for="lr">{}</label><select id="lr" name="lr">{}</select><span class="hint">{}</span>
<label for="t">{}</label><select id="t" name="t">{periods}</select><span class="hint">{dated}</span>
{}
<label for="dove">{}</label><select id="dove" name="dove">{where_opts}</select><span class="hint">{}</span>
<div class="actions"><button class="btn primary" type="submit">{}</button><a class="btn" href="/aiuto">{}</a></div>
</form></div>{}"#,
        simple_header(l),
        l.t("nav.advanced"),
        l.t("advanced.find"),
        field("tutte"),
        field("esatta"),
        field("qualsiasi"),
        field("nessuna"),
        l.t("advanced.narrow"),
        l.t("advanced.lang"),
        lang_options(&e, None, l.t("tools.any_lang"), l),
        l.t("advanced.lang_hint"),
        l.t("advanced.date"),
        field("sito"),
        l.t("advanced.where"),
        l.t("advanced.where_hint"),
        l.t("nav.advanced"),
        l.t("advanced.operators"),
        footer(l)
    );
    page(&title(l, "nav.advanced"), &prefs, &body, "")
}

pub(crate) fn build_advanced_query(a: &Advanced) -> String {
    let mut parts: Vec<String> = Vec::new();
    match a.dove.as_deref() {
        Some("title") => parts.push("allintitle:".into()),
        Some("text") => parts.push("allintext:".into()),
        Some("url") => parts.push("allinurl:".into()),
        _ => {}
    }
    let clean = |s: &Option<String>| s.as_deref().unwrap_or("").replace('"', " ").trim().to_string();
    let tutte = clean(&a.tutte);
    if !tutte.is_empty() {
        parts.push(tutte);
    }
    let esatta = clean(&a.esatta);
    if !esatta.is_empty() {
        parts.push(format!("\"{esatta}\""));
    }
    let any: Vec<String> = clean(&a.qualsiasi).split_whitespace().filter(|w| *w != "OR").map(String::from).collect();
    if !any.is_empty() {
        parts.push(any.join(" OR "));
    }
    for w in clean(&a.nessuna).split_whitespace() {
        parts.push(format!("-{}", w.trim_start_matches('-')));
    }
    let sito = clean(&a.sito);
    if !sito.is_empty() {
        parts.push(format!("site:{sito}"));
    }
    parts.join(" ")
}

pub(crate) async fn advanced_go(Query(a): Query<Advanced>) -> Redirect {
    let q = build_advanced_query(&a);
    if q.trim().is_empty() || q.trim().starts_with("allin") && q.split_whitespace().count() == 1 {
        return Redirect::to("/avanzata");
    }
    let p = Params::default();
    let t = a.t.as_deref().filter(|t| PERIODS.iter().any(|(k, _, _)| k == t));
    let lr = a.lr.as_deref().filter(|l| !l.is_empty());
    Redirect::to(&p.url(&q, t, lr, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avanzata() {
        let a = Advanced {
            tutte: Some("pomodori ciliegino".into()),
            esatta: Some("orto urbano".into()),
            qualsiasi: Some("vaso balcone".into()),
            nessuna: Some("serra -pesticidi".into()),
            sito: Some("wikipedia.org".into()),
            dove: Some("title".into()),
            ..Default::default()
        };
        assert_eq!(
            build_advanced_query(&a),
            "allintitle: pomodori ciliegino \"orto urbano\" vaso OR balcone -serra -pesticidi site:wikipedia.org"
        );
    }
}
