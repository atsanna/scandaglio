//! Pagina iniziale con la carta nautica.

use super::layout::{page, search_form, footer, BRAND_SVG};
use super::params::Params;
use super::prefs::Prefs;
use super::util::{enc, esc, fmt_int};
use super::state::AppState;
use crate::text::lang_name;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Html;
use std::sync::Arc;

/// Disegno della carta nautica (web/home.js): isobate, fondali, scandagli, sagola.
const HOME_SCRIPT: &str = concat!("<script>{", include_str!("home.js"), "}</script>");

pub(crate) async fn home(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Html<String> {
    let e = app.engine();
    let prefs = Prefs::from_headers(&headers);
    let s = e.stats();
    let label = format!("{} pagine di profondità", fmt_int(s.docs));
    let example_lang = prefs.lang.clone().or_else(|| s.langs.first().map(|(l, _)| l.clone())).unwrap_or_else(|| "it".into());
    let ops = [
        ("roma OR milano", "almeno una delle parole"),
        ("\"sistema solare\"", "la frase esatta, parola per parola"),
        ("linux -windows", "esclude le pagine che contengono una parola"),
        ("intitle:storia", "la parola deve essere nel titolo"),
        ("storia site:wikipedia.org", "solo da un sito, sottodomini compresi"),
        ("elezioni after:2025-01-01", "pubblicate dopo una data (anche before:)"),
    ];
    let mut ops_html = String::new();
    for (q, d) in ops {
        ops_html.push_str(&format!(r#"<dt><a href="/search?q={}">{}</a></dt><dd>{}</dd>"#, enc(q), esc(q), esc(d)));
    }
    let lq = format!("musica lang:{example_lang}");
    ops_html.push_str(&format!(
        r#"<dt><a href="/search?q={}">{}</a></dt><dd>solo pagine in una lingua ({})</dd>"#,
        enc(&lq),
        esc(&lq),
        esc(lang_name(&example_lang))
    ));
    let buttons = r#"<div class="btns"><button class="btn primary" type="submit">Cerca con Scandaglio</button><button class="btn" type="submit" formaction="/fortunato">Mi sento fortunato</button></div>"#;
    let body = format!(
        r#"<section class="sea" id="sea"><svg id="chart" data-label="{}" aria-hidden="true"></svg>
<div class="hero"><span class="brand" role="heading" aria-level="1">{BRAND_SVG}Scandaglio</span>
<p>Cerca nel web, in tutte le lingue.</p>{}</div></section>
<section class="below"><div class="wrap grid">
<div><h2>Come cercare</h2><dl class="ops">{ops_html}</dl><p class="note"><a href="/aiuto">Tutti gli operatori</a> · <a href="/avanzata">Ricerca avanzata</a></p></div>
<div><h2>L'indice oggi</h2><div class="figs">
<div><b>{}</b><span>pagine</span></div><div><b>{}</b><span>siti</span></div><div><b>{}</b><span>lingue</span></div></div>
<p class="note">I risultati sono ordinati per pertinenza del testo, importanza della pagina (PageRank) e parole dei link che la citano. Le forme flesse contano in 18 lingue. <a href="/stats">Statistiche complete</a></p></div>
</div></section>{}"#,
        esc(&label),
        search_form(&Params::default(), true, buttons),
        fmt_int(s.docs),
        fmt_int(s.hosts as u64),
        s.langs.iter().filter(|(l, _)| !l.is_empty()).count(),
        footer()
    );
    page("Scandaglio", &prefs, &body, HOME_SCRIPT)
}
