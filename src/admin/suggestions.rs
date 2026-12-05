//! Segnalazioni: siti da indicizzare proposti dal pubblico o aggiunti qui.
//! Le approvate vengono visitate per prime al prossimo crawl, poi passano a
//! «indicizzata».

use super::layout::{check_post, flash, fmt_time, shell, token_field};
use super::AdminState;
use crate::settings::{self, Settings};
use crate::web::esc;
use axum::extract::{Form, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize, Default)]
pub struct PageParams {
    ok: Option<String>,
    err: Option<String>,
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn status_label(s: &str) -> &str {
    match s {
        settings::PENDING => "in attesa",
        settings::APPROVED => "approvata",
        settings::REJECTED => "rifiutata",
        settings::INDEXED => "indicizzata",
        other => other,
    }
}

fn action(state: &AdminState, url: &str, status: &str, label: &str, class: &str) -> String {
    format!(
        r#"<form method="post" action="/segnalazioni/stato">{}<input type="hidden" name="url" value="{}"><input type="hidden" name="status" value="{status}"><button class="btn small {class}" type="submit">{label}</button></form>"#,
        token_field(state),
        esc(url)
    )
}

pub async fn page(State(state): State<Arc<AdminState>>, Query(p): Query<PageParams>) -> Html<String> {
    let list = Settings::open(&state.ctx.data).and_then(|s| s.suggestions()).unwrap_or_default();
    let pending = list.iter().filter(|s| s.status == settings::PENDING).count();
    let mut rows = String::new();
    for s in &list {
        let mut acts = String::new();
        if s.status != settings::APPROVED && s.status != settings::INDEXED {
            acts.push_str(&action(&state, &s.url, settings::APPROVED, "Approva", "primary"));
        }
        if s.status == settings::PENDING || s.status == settings::APPROVED {
            acts.push_str(&action(&state, &s.url, settings::REJECTED, "Rifiuta", ""));
        }
        acts.push_str(&action(&state, &s.url, "elimina", "Elimina", "danger"));
        rows.push_str(&format!(
            r#"<tr><td><a href="{}" rel="noopener noreferrer">{}</a>{}</td><td>{}</td><td><span class="st st-{}">{}</span></td><td>{}</td><td class="act">{acts}</td></tr>"#,
            esc(&s.url),
            esc(&s.url),
            if s.note.is_empty() { String::new() } else { format!(r#"<div class="muted small">{}</div>"#, esc(&s.note)) },
            esc(&s.source),
            esc(&s.status.replace('_', "-")),
            status_label(&s.status),
            fmt_time(s.added),
        ));
    }
    let table = if list.is_empty() {
        r#"<p class="sub">Nessuna segnalazione.</p>"#.into()
    } else {
        format!(r#"<div class="scroll"><table class="grid"><thead><tr><th>Indirizzo</th><th>Fonte</th><th>Stato</th><th>Arrivata</th><th></th></tr></thead><tbody>{rows}</tbody></table></div>"#)
    };
    let body = format!(
        r#"<h1>Segnalazioni{}</h1>{}
<p class="lead">Chiunque può segnalare un sito dalla pagina pubblica «Segnala un sito»: la segnalazione resta in attesa finché non la approvi. Le approvate vengono visitate per prime al prossimo crawl, anche oltre il limite di pagine, e poi passano a «indicizzata». Quelle aggiunte qui sono approvate subito.</p>
<div class="cards"><section class="card"><h2>Aggiungi</h2><form class="stack-form" method="post" action="/segnalazioni">{}
<label for="url">Indirizzo</label><input id="url" name="url" type="url" placeholder="https://www.esempio.it/" required>
<label for="note">Nota (facoltativa)</label><input id="note" name="note" type="text" maxlength="200">
<button class="btn primary" type="submit">Aggiungi e approva</button></form></section>
<section class="card wide"><h2>Elenco</h2>{table}</section></div>"#,
        if pending > 0 { format!(" <small class=\"badge\">{pending} in attesa</small>") } else { String::new() },
        flash(p.ok.as_deref(), p.err.as_deref()),
        token_field(&state),
    );
    shell("Segnalazioni", "/segnalazioni", &body, None)
}

#[derive(Deserialize)]
pub struct AddForm {
    t: String,
    url: String,
    note: Option<String>,
}

pub async fn add(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<AddForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let Some(u) = crate::urlnorm::parse_abs(&f.url) else {
        return Redirect::to("/segnalazioni?err=Indirizzo+non+valido:+serve+http://+o+https://").into_response();
    };
    let note = f.note.unwrap_or_default();
    match Settings::open(&state.ctx.data).and_then(|s| s.add_suggestion(u.as_str(), note.trim(), "amministrazione", settings::APPROVED)) {
        Ok(true) => Redirect::to("/segnalazioni?ok=Segnalazione+aggiunta+e+approvata").into_response(),
        Ok(false) => Redirect::to("/segnalazioni?err=Questo+indirizzo+è+già+nell'elenco").into_response(),
        Err(e) => Redirect::to(&format!("/segnalazioni?err={}", enc(&e.to_string()))).into_response(),
    }
}

#[derive(Deserialize)]
pub struct StatusForm {
    t: String,
    url: String,
    status: String,
}

pub async fn set_status(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<StatusForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let res = Settings::open(&state.ctx.data).and_then(|s| match f.status.as_str() {
        "elimina" => s.delete_suggestion(&f.url),
        st @ (settings::APPROVED | settings::REJECTED) => s.set_suggestion_status(&f.url, st),
        _ => Err(anyhow::anyhow!("stato non valido")),
    });
    match res {
        Ok(()) => Redirect::to("/segnalazioni?ok=Fatto").into_response(),
        Err(e) => Redirect::to(&format!("/segnalazioni?err={}", enc(&e.to_string()))).into_response(),
    }
}
