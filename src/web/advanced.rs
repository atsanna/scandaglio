//! Ricerca avanzata: un modulo che compone la query con gli operatori.

use super::layout::{footer, page, simple_header};
use super::params::{Params, PERIODS};
use super::prefs::Prefs;
use super::util::{fmt_int, lang_options};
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
    let mut periods = String::from(r#"<option value="">In qualsiasi momento</option>"#);
    for (k, l, _) in PERIODS {
        periods.push_str(&format!(r#"<option value="{k}">{l}</option>"#));
    }
    let field = |id: &str, label: &str, hint: &str| {
        format!(r#"<label for="{id}">{label}</label><input type="text" id="{id}" name="{id}" autocomplete="off"><span class="hint">{hint}</span>"#)
    };
    let body = format!(
        r#"{}<div class="wrap doc"><h1>Ricerca avanzata</h1>
<form class="form" action="/avanzata/cerca" method="get">
<h2>Trova pagine con</h2>
{}{}{}{}
<h2>Poi restringi i risultati per</h2>
<label for="lr">Lingua</label><select id="lr" name="lr">{}</select><span class="hint">Pagine scritte nella lingua scelta.</span>
<label for="t">Data di pubblicazione</label><select id="t" name="t">{periods}</select><span class="hint">Solo pagine che dichiarano una data ({} su {}).</span>
{}
<label for="dove">Termini che compaiono</label><select id="dove" name="dove"><option value="">ovunque nella pagina</option><option value="title">nel titolo della pagina</option><option value="text">nel testo della pagina</option><option value="url">nell'indirizzo della pagina</option></select><span class="hint">Dove cercare le parole.</span>
<div class="actions"><button class="btn primary" type="submit">Ricerca avanzata</button><a class="btn" href="/aiuto">Operatori da scrivere direttamente</a></div>
</form></div>{}"#,
        simple_header(),
        field("tutte", "tutte queste parole:", "Scrivi le parole importanti: <code>pomodori ciliegino</code>"),
        field("esatta", "questa esatta parola o frase:", "Tra virgolette: <code>\"pomodori ciliegino\"</code>"),
        field("qualsiasi", "una qualsiasi di queste parole:", "OR tra le parole: <code>piccole OR standard</code>"),
        field("nessuna", "nessuna di queste parole:", "Un trattino davanti: <code>-roditori -\"Jack Russell\"</code>"),
        lang_options(&e, None, "Qualsiasi lingua"),
        fmt_int(e.stats().dated),
        fmt_int(e.stats().docs),
        field("sito", "sito o dominio:", "Per esempio <code>wikipedia.org</code> o <code>it.wikipedia.org</code>"),
        footer()
    );
    page("Ricerca avanzata · Scandaglio", &prefs, &body, "")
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
