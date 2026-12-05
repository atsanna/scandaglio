//! Impostazioni di chi cerca.

use super::layout::{footer, page, simple_header};
use super::prefs::Prefs;
use super::util::lang_options;
use super::state::AppState;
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

pub(crate) async fn settings(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(sq): Query<SettingsQuery>) -> Html<String> {
    let e = app.engine();
    let prefs = Prefs::from_headers(&headers);
    let mut per_page = String::new();
    for n in [10, 20, 30, 50] {
        per_page.push_str(&format!(
            r#"<label><input type="radio" name="n" value="{n}"{}>{n}</label>"#,
            if prefs.per_page == n { " checked" } else { "" }
        ));
    }
    let check = |name: &str, on: bool, label: &str| {
        format!(r#"<label><input type="checkbox" name="{name}" value="1"{}>{label}</label>"#, if on { " checked" } else { "" })
    };
    let saved = if sq.salvate.is_some() { r#"<p class="saved" role="status">Impostazioni salvate.</p>"# } else { "" };
    let body = format!(
        r#"{}<div class="wrap doc"><h1>Impostazioni</h1>{saved}
<form class="form" action="/impostazioni/salva" method="get">
<h2>Risultati</h2>
<span><b>Risultati per pagina</b></span><div class="choices">{per_page}</div><span class="hint">Più risultati per pagina, meno clic.</span>
<span><b>Dove aprire i risultati</b></span><div class="choices">{}</div><span class="hint">Ogni risultato in una nuova scheda del browser.</span>
<label for="lang">Lingua da favorire</label><select id="lang" name="lang">{}</select><span class="hint">Le pagine in questa lingua salgono nell'ordinamento; le altre restano.</span>
<h2>Ricerca</h2>
<span><b>Suggerimenti</b></span><div class="choices">{}</div><span class="hint">Completa le parole mentre scrivi.</span>
<span><b>SafeSearch</b></span><div class="choices">{}</div><span class="hint">Esclude i siti dell'elenco pubblico dei siti per adulti (UT1, Università di Tolosa).</span>
<div class="actions"><button class="btn primary" type="submit">Salva</button><a class="btn" href="/">Annulla</a></div>
</form>
<p class="hint">Le impostazioni restano solo in un cookie di questo browser: il server non le registra.</p></div>{}"#,
        simple_header(),
        check("tab", prefs.new_tab, "Apri in una nuova scheda"),
        lang_options(&e, prefs.lang.as_deref(), "Nessuna preferenza"),
        check("ac", prefs.autocomplete, "Mostra suggerimenti durante la digitazione"),
        check("safe", prefs.safe, "Nascondi i siti per adulti"),
        footer()
    );
    page("Impostazioni · Scandaglio", &prefs, &body, "")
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
        ..Default::default()
    };
    ([(header::SET_COOKIE, prefs.to_cookie())], Redirect::to("/impostazioni?salvate=1")).into_response()
}
