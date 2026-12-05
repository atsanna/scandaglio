//! Pesi dei siti: promuovere fra i primi risultati, retrocedere, escludere.
//! Il server pubblico applica le modifiche entro pochi secondi, senza riavvio.

use super::layout::{check_post, flash, fmt_time, shell, token_field};
use super::AdminState;
use crate::search::{Results, SearchOptions};
use crate::settings::{normalize_site, Settings};
use crate::web::esc;
use axum::extract::{Form, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Deserialize, Default)]
pub struct PageParams {
    site: Option<String>,
    q: Option<String>,
    ok: Option<String>,
    err: Option<String>,
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn fmt_w(w: f64) -> String {
    let s = format!("{w:.2}");
    s.trim_end_matches('0').trim_end_matches('.').replace('.', ",")
}

pub async fn page(State(state): State<Arc<AdminState>>, Query(p): Query<PageParams>) -> Html<String> {
    let st = state.clone();
    let body = tokio::task::spawn_blocking(move || render(&st, &p)).await.unwrap_or_else(|e| e.to_string());
    shell("Pesi dei siti", "/pesi", &body, None)
}

fn render(state: &AdminState, p: &PageParams) -> String {
    let boosts = Settings::open(&state.ctx.data).and_then(|s| s.boosts()).unwrap_or_default();
    let site = p.site.clone().unwrap_or_default();
    let current = boosts.iter().find(|b| b.site == site);
    let (w, note) = current.map(|b| (fmt_w(b.weight).replace(',', "."), b.note.clone())).unwrap_or(("2".into(), String::new()));
    let mut rows = String::new();
    for b in &boosts {
        let kind = if b.weight <= 0.0 {
            r#"<span class="st st-esclusa">escluso</span>"#.to_string()
        } else if b.weight >= 1.0 {
            format!(r#"<span class="st st-promosso">× {}</span>"#, fmt_w(b.weight))
        } else {
            format!(r#"<span class="st st-retrocesso">× {}</span>"#, fmt_w(b.weight))
        };
        rows.push_str(&format!(
            r#"<tr><td><a href="/sito?h={}">{}</a></td><td>{kind}</td><td>{}</td><td>{}</td><td class="act"><a class="btn small" href="/pesi?site={}">Modifica</a><form method="post" action="/pesi/elimina">{}<input type="hidden" name="site" value="{}"><button class="btn small danger" type="submit">Togli</button></form></td></tr>"#,
            enc(&b.site),
            esc(&b.site),
            esc(&b.note),
            fmt_time(b.updated),
            enc(&b.site),
            token_field(state),
            esc(&b.site),
        ));
    }
    let table = if boosts.is_empty() {
        r#"<p class="sub">Nessun peso: tutti i siti hanno peso 1.</p>"#.to_string()
    } else {
        format!(r#"<div class="scroll"><table class="grid"><thead><tr><th>Sito</th><th>Peso</th><th>Nota</th><th>Modificato</th><th></th></tr></thead><tbody>{rows}</tbody></table></div>"#)
    };
    format!(
        r#"<h1>Pesi dei siti</h1>{}
<p class="lead">Il peso moltiplica il punteggio delle pagine del sito e dei suoi sottodomini: <b>1</b> è neutro, <b>2</b> raddoppia, <b>0,5</b> dimezza, <b>0</b> esclude il sito dai risultati. Vale la regola più specifica: <code>it.wikipedia.org</code> prima di <code>wikipedia.org</code>. Il server pubblico applica le modifiche entro 5 secondi.</p>
<div class="cards"><section class="card"><h2>{}</h2>
<form class="stack-form" method="post" action="/pesi">{}
<label for="site">Sito</label><input id="site" name="site" type="text" value="{}" placeholder="esempio.it" required>
<label for="weight">Peso, da 0 a 10</label><div class="weight"><input id="weight" name="weight" type="number" min="0" max="10" step="0.1" value="{w}" required>
<span class="presets"><button type="button" data-w="0">escludi</button><button type="button" data-w="0.5">× 0,5</button><button type="button" data-w="2">× 2</button><button type="button" data-w="5">× 5</button></span></div>
<label for="note">Nota (facoltativa)</label><input id="note" name="note" type="text" value="{}" maxlength="200" placeholder="perché questo peso">
<button class="btn primary" type="submit">Salva il peso</button></form></section>
<section class="card"><h2>Pesi attivi</h2>{table}</section></div>
{}
<script>document.querySelectorAll('.presets button').forEach(b=>b.addEventListener('click',()=>{{document.getElementById('weight').value=b.dataset.w}}))</script>"#,
        flash(p.ok.as_deref(), p.err.as_deref()),
        if current.is_some() { "Modifica il peso" } else { "Aggiungi un peso" },
        token_field(state),
        esc(&site),
        esc(&note),
        preview(state, p.q.as_deref().unwrap_or("")),
    )
}

/// La stessa ricerca senza pesi e con i pesi, con lo spostamento di ogni risultato.
fn preview(state: &AdminState, q: &str) -> String {
    let form = format!(
        r#"<section class="card wide"><h2>Anteprima</h2><form class="inline" method="get" action="/pesi"><input type="search" name="q" value="{}" placeholder="Prova una ricerca" aria-label="Ricerca di prova"><button class="btn" type="submit">Confronta</button></form>"#,
        esc(q)
    );
    if q.trim().is_empty() {
        return form + "</section>";
    }
    let Some(e) = state.engine() else { return form + "<p>Indice non disponibile.</p></section>" };
    let run = |use_boosts: bool| e.search(q, &SearchOptions { use_boosts, ..Default::default() }).ok();
    let (Some(plain), Some(weighted)) = (run(false), run(true)) else { return form + "</section>" };
    let before: HashMap<&str, usize> = plain.hits.iter().enumerate().map(|(i, h)| (h.url.as_str(), i)).collect();
    let list = |r: &Results, compare: bool| -> String {
        let mut s = String::from("<ol class=\"cmp\">");
        for (i, h) in r.hits.iter().enumerate() {
            let mv = if !compare {
                String::new()
            } else {
                match before.get(h.url.as_str()) {
                    Some(&j) if j > i => format!(r#"<span class="up">↑{}</span>"#, j - i),
                    Some(&j) if j < i => format!(r#"<span class="down">↓{}</span>"#, i - j),
                    Some(_) => String::new(),
                    None => r#"<span class="up">nuovo</span>"#.into(),
                }
            };
            s.push_str(&format!(r#"<li>{mv}<b>{}</b><span>{}</span></li>"#, esc(&h.title), esc(&h.host)));
        }
        s + "</ol>"
    };
    format!(
        r#"{form}<div class="two"><div><h3>Senza pesi</h3>{}</div><div><h3>Con i pesi</h3>{}</div></div></section>"#,
        list(&plain, false),
        list(&weighted, true)
    )
}

#[derive(Deserialize)]
pub struct SaveForm {
    t: String,
    site: String,
    weight: String,
    note: Option<String>,
}

pub async fn save(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<SaveForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let Some(site) = normalize_site(&f.site) else {
        return Redirect::to("/pesi?err=Sito+non+valido").into_response();
    };
    let weight: f64 = match f.weight.replace(',', ".").trim().parse() {
        Ok(w) if (0.0..=10.0).contains(&w) => w,
        _ => return Redirect::to("/pesi?err=Il+peso+va+da+0+a+10").into_response(),
    };
    let note = f.note.unwrap_or_default();
    match Settings::open(&state.ctx.data).and_then(|s| s.set_boost(&site, weight, note.trim())) {
        Ok(()) => Redirect::to(&format!("/pesi?ok={}", enc(&format!("Peso di {site} salvato: {}", fmt_w(weight))))).into_response(),
        Err(e) => Redirect::to(&format!("/pesi?err={}", enc(&e.to_string()))).into_response(),
    }
}

#[derive(Deserialize)]
pub struct DeleteForm {
    t: String,
    site: String,
}

pub async fn delete(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<DeleteForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    match Settings::open(&state.ctx.data).and_then(|s| s.delete_boost(&f.site)) {
        Ok(()) => Redirect::to(&format!("/pesi?ok={}", enc(&format!("Peso di {} tolto: torna a 1", f.site)))).into_response(),
        Err(e) => Redirect::to(&format!("/pesi?err={}", enc(&e.to_string()))).into_response(),
    }
}
