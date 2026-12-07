// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Ricerche di prova: elenco, modulo per aggiungerne o modificarne una con i
//! suoi risultati attesi, cancellazione. Il file data/valutazione.toml si
//! riscrive in modo atomico (file temporaneo e poi rinomina).

use super::PATH;
use crate::admin::layout::{check_post, token_field};
use crate::admin::ui::{lang_name, msg, redirect};
use crate::admin::AdminState;
use crate::eval::judgments::{self, Query, QueryKind};
use crate::eval::pattern::{Expected, Kind};
use crate::i18n::L;
use crate::web::esc;
use axum::extract::{Form, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde::Deserialize;
use std::sync::Arc;

/// Righe vuote in più nel modulo, per aggiungere risultati attesi.
const BLANK_ROWS: usize = 3;

fn t(l: L, k: &str) -> &'static str {
    l.t(&format!("admin.assess.{k}"))
}

fn options(pairs: &[(String, String)], chosen: &str) -> String {
    let mut h = String::new();
    if !pairs.iter().any(|(v, _)| v == chosen) && !chosen.is_empty() {
        h.push_str(&format!(r#"<option value="{0}" selected>{0}</option>"#, esc(chosen)));
    }
    for (v, label) in pairs {
        let on = if v == chosen { " selected" } else { "" };
        h.push_str(&format!(r#"<option value="{}"{on}>{}</option>"#, esc(v), esc(label)));
    }
    h
}

/// Una riga del modulo per un risultato atteso (vuota se `e` è None).
fn expected_row(l: L, e: Option<&Expected>) -> String {
    let kinds: Vec<(String, String)> = Kind::ALL.iter().map(|k| (k.key().to_string(), t(l, &format!("pat_{}", k.key())).to_string())).collect();
    let grades: Vec<(String, String)> = (1..=3).map(|g| (g.to_string(), t(l, &format!("grade_{g}")).to_string())).collect();
    let kind = e.map_or("host", |e| e.kind.key());
    let grade = e.map_or("3".to_string(), |e| e.grade.to_string());
    format!(
        r#"<div class="exp-row"><select name="ek" aria-label="{}">{}</select><input name="ev" value="{}" placeholder="comune.cagliari.it" aria-label="{}" spellcheck="false"><select name="eg" aria-label="{}">{}</select></div>"#,
        t(l, "f_pattern"),
        options(&kinds, kind),
        esc(e.map_or("", |e| e.value.as_str())),
        t(l, "f_value"),
        t(l, "f_grade"),
        options(&grades, &grade)
    )
}

/// `new_text`: testo già scritto per una ricerca nuova (dai voti «non utile» della panoramica AI).
fn form_card(state: &AdminState, l: L, q: Option<&Query>, new_text: Option<&str>) -> String {
    let mut langs: Vec<(String, String)> = crate::urlnorm::LANG_CODES.iter().map(|c| (c.to_string(), format!("{} ({c})", lang_name(l, c)))).collect();
    langs.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    let kinds: Vec<(String, String)> = QueryKind::ALL.iter().map(|k| (k.key().to_string(), t(l, &format!("kind_{}", k.key())).to_string())).collect();
    let mut rows: String = q.map(|q| q.expected.iter().map(|e| expected_row(l, Some(e))).collect()).unwrap_or_default();
    for _ in 0..BLANK_ROWS {
        rows.push_str(&expected_row(l, None));
    }
    let (title, cancel) = match q {
        Some(_) => (t(l, "form_edit"), format!(r#" <a class="btn" href="{PATH}#modifica">{}</a>"#, t(l, "cancel"))),
        None => (t(l, "form_new"), String::new()),
    };
    format!(
        r#"<section class="card wide" id="modifica"><h2>{title}</h2><form class="stack-form" method="post" action="{PATH}/salva">{}
<input type="hidden" name="orig" value="{}">
<label for="as-text">{}</label><input id="as-text" name="text" required maxlength="300" value="{}">
<label for="as-lang">{}</label><select id="as-lang" name="lang">{}</select>
<label for="as-kind">{}</label><select id="as-kind" name="kind">{}</select>
<label for="as-notes">{}</label><textarea id="as-notes" name="notes" rows="2">{}</textarea>
<label>{}</label>{rows}<p class="muted small">{}</p>
<div><button class="btn primary" type="submit">{}</button>{cancel}</div></form></section>"#,
        token_field(state),
        esc(&q.map(Query::id).unwrap_or_default()),
        t(l, "f_text"),
        esc(q.map_or(new_text.unwrap_or(""), |q| q.text.as_str())),
        t(l, "f_lang"),
        options(&langs, q.map_or(l.code(), |q| q.lang.as_str())),
        t(l, "f_kind"),
        options(&kinds, q.map_or("info", |q| q.kind.key())),
        t(l, "f_notes"),
        esc(q.map_or("", |q| q.notes.as_str())),
        t(l, "f_expected"),
        t(l, "f_expected_hint"),
        t(l, "save"),
    )
}

fn list_card(state: &AdminState, l: L, queries: &[Query]) -> String {
    let mut rows = String::new();
    for q in queries {
        let id = q.id();
        let expected = if q.expected.is_empty() {
            format!(r#"<span class="muted">{}</span>"#, t(l, "unjudged"))
        } else {
            q.expected.iter().map(|e| format!("<code>{}</code> {}", esc(&e.value), e.grade)).collect::<Vec<_>>().join("<br>")
        };
        rows.push_str(&format!(
            r#"<tr><td>{}</td><td>{}</td><td>{}</td><td class="small">{expected}</td><td class="small muted">{}</td><td class="act"><a class="btn small" href="{PATH}?q={}#modifica">{}</a> <form method="post" action="{PATH}/elimina">{}<input type="hidden" name="id" value="{}"><button class="btn small danger" type="submit">{}</button></form></td></tr>"#,
            esc(&q.text),
            esc(&q.lang),
            t(l, &format!("kind_{}", q.kind.key())),
            esc(&q.notes),
            url::form_urlencoded::byte_serialize(id.as_bytes()).collect::<String>(),
            t(l, "edit"),
            token_field(state),
            esc(&id),
            t(l, "delete"),
        ));
    }
    format!(
        r#"<section class="card wide"><h2>{}</h2><div class="scroll"><table class="grid"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th></th></tr></thead><tbody>{rows}</tbody></table></div></section>"#,
        esc(&l.f("admin.assess.queries_title", &[("n", &queries.len())])),
        t(l, "th_query"),
        t(l, "th_lang"),
        t(l, "th_kind"),
        t(l, "th_expected"),
        t(l, "th_notes"),
    )
}

/// Modulo (vuoto, o con la ricerca `edit`) ed elenco delle ricerche.
pub fn cards(state: &AdminState, l: L, queries: &[Query], edit: Option<&str>, new_text: Option<&str>) -> String {
    let current = edit.and_then(|id| queries.iter().find(|q| q.id() == id));
    form_card(state, l, current, new_text) + &list_card(state, l, queries)
}

/// La ricerca descritta dal modulo; i risultati attesi senza valore si tolgono.
fn from_form(pairs: &[(String, String)]) -> anyhow::Result<Query> {
    let one = |k: &str| pairs.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim().to_string()).unwrap_or_default();
    let all = |k: &str| pairs.iter().filter(|(n, _)| n == k).map(|(_, v)| v.trim().to_string()).collect::<Vec<_>>();
    let (kinds, values, grades) = (all("ek"), all("ev"), all("eg"));
    let mut expected = Vec::new();
    for (i, value) in values.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
        let kind = kinds.get(i).and_then(|k| Kind::from_key(k)).ok_or_else(|| anyhow::anyhow!("tipo di risultato atteso non valido"))?;
        let grade = grades.get(i).and_then(|g| g.parse().ok()).unwrap_or(0);
        expected.push(Expected { kind, value: value.clone(), grade });
    }
    let kind = QueryKind::from_key(&one("kind")).unwrap_or(QueryKind::Info);
    let q = Query { text: one("text"), lang: one("lang").to_lowercase(), kind, notes: one("notes"), expected };
    judgments::check(&q)?;
    Ok(q)
}

/// Aggiunge `q`, o sostituisce quella con identità `orig` restando al suo posto;
/// falso se un'altra ricerca ha già lo stesso testo e la stessa lingua.
fn upsert(queries: &mut Vec<Query>, orig: &str, q: Query) -> bool {
    let id = q.id();
    if queries.iter().any(|o| o.id() == id && o.id() != orig) {
        return false;
    }
    match queries.iter().position(|o| !orig.is_empty() && o.id() == orig) {
        Some(p) => queries[p] = q,
        None => queries.push(q),
    }
    true
}

pub async fn save(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(pairs): Form<Vec<(String, String)>>) -> Response {
    let token = pairs.iter().find(|(k, _)| k == "t").map(|(_, v)| v.as_str()).unwrap_or("");
    if let Err(r) = check_post(&state, &headers, token) {
        return r;
    }
    let orig = pairs.iter().find(|(k, _)| k == "orig").map(|(_, v)| v.clone()).unwrap_or_default();
    let result = (|| -> anyhow::Result<(bool, String)> {
        let q = from_form(&pairs)?;
        let mut queries = judgments::load(&state.ctx.data)?;
        let text = q.text.clone();
        if !upsert(&mut queries, &orig, q) {
            return Ok((false, text));
        }
        judgments::save(&state.ctx.data, &queries)?;
        Ok((true, text))
    })();
    match result {
        Ok((true, text)) => redirect(PATH, "ok", &msg("assess_saved", &[("q", &text)])),
        Ok((false, text)) => redirect(PATH, "err", &msg("assess_dup", &[("q", &text)])),
        Err(e) => redirect(PATH, "err", &format!("{e:#}")),
    }
}

#[derive(Deserialize)]
pub struct DeleteForm {
    t: String,
    id: String,
}

pub async fn delete(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<DeleteForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let result = (|| -> anyhow::Result<bool> {
        let mut queries = judgments::load(&state.ctx.data)?;
        let before = queries.len();
        queries.retain(|q| q.id() != f.id);
        if queries.len() == before {
            return Ok(false);
        }
        judgments::save(&state.ctx.data, &queries)?;
        Ok(true)
    })();
    match result {
        Ok(true) => redirect(PATH, "ok", "assess_deleted"),
        Ok(false) => redirect(PATH, "err", "assess_not_found"),
        Err(e) => redirect(PATH, "err", &format!("{e:#}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn modulo_e_sostituzione() {
        let f = pairs(&[
            ("text", " python "), ("lang", "EN"), ("kind", "nav"), ("notes", ""),
            ("ek", "url"), ("ev", "https://www.python.org/"), ("eg", "3"),
            ("ek", "host"), ("ev", ""), ("eg", "3"),
            ("ek", "host"), ("ev", "python.org"), ("eg", "2"),
        ]);
        let q = from_form(&f).unwrap();
        assert_eq!((q.text.as_str(), q.lang.as_str(), q.kind), ("python", "en", QueryKind::Nav));
        assert_eq!(q.expected.len(), 2);
        assert_eq!(q.expected[1], Expected { kind: Kind::Host, value: "python.org".into(), grade: 2 });
        assert!(from_form(&pairs(&[("text", ""), ("lang", "it")])).is_err());
        assert!(from_form(&pairs(&[("text", "a"), ("lang", "it"), ("ek", "boh"), ("ev", "x"), ("eg", "1")])).is_err());

        let mut list = vec![q.clone(), Query { text: "rust".into(), ..q.clone() }];
        // Modifica sul posto, anche cambiando il testo.
        assert!(upsert(&mut list, "en:python", Query { text: "python org".into(), ..q.clone() }));
        assert_eq!(list[0].text, "python org");
        // Un doppione non passa; una nuova si aggiunge in fondo.
        assert!(!upsert(&mut list, "", Query { text: "Rust".into(), ..q.clone() }));
        assert!(upsert(&mut list, "", Query { text: "go".into(), ..q.clone() }));
        assert_eq!(list.len(), 3);
        assert_eq!(judgments::id_of("en", "go"), list[2].id());
    }
}
