// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Anteprima di un profilo: la stessa ricerca senza profilo e con il profilo,
//! i primi 10 risultati affiancati, con lo spostamento di ogni risultato; e il
//! pulsante per valutarlo sull'insieme di prova.

use super::super::layout::token_field;
use super::super::AdminState;
use super::{t, PATH};
use crate::i18n::L;
use crate::profiles::{Active, Profile};
use crate::search::{Results, SearchOptions};
use crate::web::esc;
use std::collections::HashMap;
use std::sync::Arc;

/// Risultati mostrati per parte.
const TOP: usize = 10;

fn list(l: L, r: &Results, before: Option<&HashMap<&str, usize>>) -> String {
    if r.hits.is_empty() {
        return format!(r#"<p class="muted">{}</p>"#, t(l, "no_hits"));
    }
    let mut s = String::from(r#"<ol class="cmp">"#);
    for (i, h) in r.hits.iter().take(TOP).enumerate() {
        let mv = match before.map(|b| b.get(h.url.as_str())) {
            None => String::new(),
            Some(Some(&j)) if j > i => format!(r#"<span class="up">↑{}</span>"#, j - i),
            Some(Some(&j)) if j < i => format!(r#"<span class="down">↓{}</span>"#, i - j),
            Some(Some(_)) => String::new(),
            Some(None) => format!(r#"<span class="up">{}</span>"#, t(l, "new_hit")),
        };
        s.push_str(&format!(r#"<li>{mv}<b>{}</b><span>{}</span></li>"#, esc(&h.title), esc(&h.url)));
    }
    s + "</ol>"
}

/// Il riquadro dell'anteprima per il profilo `key` (o il primo) e la ricerca `q`.
pub fn card(state: &AdminState, l: L, profiles: &[Profile], key: Option<&str>, q: &str) -> String {
    let Some(chosen) = key.and_then(|k| profiles.iter().find(|p| p.key == k)).or(profiles.first()) else { return String::new() };
    let lang = l.code();
    let opts: String = profiles
        .iter()
        .map(|p| format!(r#"<option value="{}"{}>{}</option>"#, esc(&p.key), if p.key == chosen.key { " selected" } else { "" }, esc(p.label(lang))))
        .collect();
    let mut h = format!(
        r#"<section class="card wide" id="anteprima"><h2>{}</h2><p class="sub">{}</p><form class="inline" method="get" action="{PATH}#anteprima"><select name="pr" aria-label="{}">{opts}</select><input type="search" name="q" value="{}" placeholder="{}" aria-label="{}"><button class="btn" type="submit">{}</button></form>"#,
        t(l, "preview"),
        t(l, "preview_lead"),
        t(l, "th_name"),
        esc(q),
        t(l, "try_placeholder"),
        t(l, "try_placeholder"),
        t(l, "compare"),
    );
    if !q.trim().is_empty() {
        h.push_str(&compare(state, l, chosen, q));
    }
    h.push_str(&format!(
        r#"<form method="post" action="{PATH}/valuta">{}<input type="hidden" name="key" value="{}"><button class="btn" type="submit">{}</button> <span class="muted small">{}</span></form></section>"#,
        token_field(state),
        esc(&chosen.key),
        t(l, "evaluate"),
        t(l, "evaluate_hint"),
    ));
    h
}

fn compare(state: &AdminState, l: L, p: &Profile, q: &str) -> String {
    let Some(e) = state.engine() else { return format!("<p>{}</p>", t(l, "no_index")) };
    let active = match Active::new(Arc::new(p.clone()), &crate::config::current()) {
        Ok(a) => Arc::new(a),
        Err(err) => return format!(r#"<p class="flash err">{}</p>"#, esc(&format!("{err:#}"))),
    };
    let base = SearchOptions { per_page: TOP, ..Default::default() };
    let plain = e.search(q, &base);
    let with = e.search(q, &SearchOptions { profile: Some(active), ..base.clone() });
    let (plain, with) = match (plain, with) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(err), _) | (_, Err(err)) => return format!(r#"<p class="flash err">{}</p>"#, esc(&format!("{err:#}"))),
    };
    let before: HashMap<&str, usize> = plain.hits.iter().enumerate().map(|(i, h)| (h.url.as_str(), i)).collect();
    format!(
        r#"<div class="two"><div><h3>{} <span class="muted small">({})</span></h3>{}</div><div><h3>{} <span class="muted small">({})</span></h3>{}</div></div>"#,
        t(l, "without"),
        crate::web::fmt_int_l(plain.total as u64, l),
        list(l, &plain, None),
        esc(&l.f("admin.profiles.with", &[("name", &p.label(l.code()))])),
        crate::web::fmt_int_l(with.total as u64, l),
        list(l, &with, Some(&before)),
    )
}
