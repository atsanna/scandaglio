//! Pagina Configurazione: tutte le opzioni di scandaglio.toml, con la loro
//! spiegazione, modificabili. Il file si riscrive conservando commenti e
//! formattazione; il server pubblico applica i valori nuovi entro pochi
//! secondi, i lavori dal loro prossimo avvio.

use super::layout::{check_post, flash, shell, token_field};
use super::AdminState;
use crate::config::form::{self, Kind};
use crate::web::esc;
use axum::extract::{Form, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Deserialize, Default)]
pub struct PageParams {
    ok: Option<String>,
    err: Option<String>,
}

/// Titolo di ogni sezione e quando i suoi valori hanno effetto.
fn section_info(name: &str) -> (&'static str, &'static str) {
    match name {
        "" => ("Generale", "al riavvio dei servizi"),
        "crawl" => ("Crawler", "dal prossimo crawl"),
        "refresh" => ("Aggiornamento e pulizia", "dal prossimo aggiornamento"),
        "index" => ("Indice", "dalla prossima indicizzazione"),
        "search" => ("Ricerca e ordinamento", "subito"),
        "semantic" => ("Ricerca semantica", "subito per la ricerca, dal prossimo calcolo per i vettori"),
        "import" => ("Import da Common Crawl", "dal prossimo import"),
        "ai" => ("Risposta AI", "subito"),
        "server" => ("Server pubblico", "subito; indirizzo e HTTPS al riavvio"),
        "admin" => ("Amministrazione", "al riavvio dell'amministrazione"),
        _ => ("Altre opzioni", "dal prossimo avvio"),
    }
}

fn input(f: &form::Field) -> String {
    let name = esc(&f.name);
    let v = esc(&f.value);
    match f.kind {
        Kind::Bool => {
            let on = f.value == "true";
            format!(
                r#"<select name="{name}" id="{name}"><option value="true"{}>sì</option><option value="false"{}>no</option></select>"#,
                if on { " selected" } else { "" },
                if on { "" } else { " selected" }
            )
        }
        Kind::Int => format!(r#"<input type="number" step="1" name="{name}" id="{name}" value="{v}">"#),
        Kind::Float => format!(r#"<input type="number" step="any" name="{name}" id="{name}" value="{v}">"#),
        Kind::Text => format!(r#"<input type="text" name="{name}" id="{name}" value="{v}" spellcheck="false">"#),
        Kind::Secret => {
            let ph = if f.secret_set { "•••••••• salvata: lascia vuoto per non cambiarla" } else { "non impostata" };
            format!(r#"<input type="password" name="{name}" id="{name}" value="" placeholder="{ph}" autocomplete="off" spellcheck="false">"#)
        }
        Kind::List => format!(r#"<textarea name="{name}" id="{name}" rows="{}" spellcheck="false">{v}</textarea>"#, f.value.lines().count().clamp(2, 8)),
    }
}

fn render(state: &AdminState, p: &PageParams) -> String {
    let path = state.config_file();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let sections = match form::describe(&text) {
        Ok(s) => s,
        Err(e) => return format!(r#"<h1>Configurazione</h1><p class="flash err">{} non leggibile: {}</p>"#, esc(&path.display().to_string()), esc(&e.to_string())),
    };
    let mut h = format!(
        r#"<h1>Configurazione</h1>{}<p class="lead">File: <code>{}</code>. Ogni opzione mostra il valore in uso; quelle mai cambiate hanno il valore predefinito.</p><form method="post" class="cfg">{}"#,
        flash(p.ok.as_deref(), p.err.as_deref()),
        esc(&path.display().to_string()),
        token_field(state)
    );
    for s in &sections {
        let (title, when) = section_info(&s.name);
        let id = if s.name.is_empty() { "generale" } else { s.name.as_str() };
        h.push_str(&format!(r#"<details class="cfgsec" id="{id}"><summary><span>{title}</span><small>{}</small><em>effetto: {when}</em></summary>"#, esc(&s.name)));
        for f in &s.fields {
            let changed = if f.value != f.default { r#" <span class="tag">modificato</span>"# } else { "" };
            h.push_str(&format!(
                r#"<div class="cfgrow"><label for="{}"><code>{}</code>{changed}<span class="help">{}</span></label>{}</div>"#,
                esc(&f.name),
                esc(&f.key),
                esc(&f.help),
                input(f)
            ));
        }
        h.push_str("</details>");
    }
    h.push_str(r#"<div class="cfgsave"><button type="submit">Salva la configurazione</button><span>I valori vengono controllati prima di salvare.</span></div></form>"#);
    h
}

pub async fn page(State(state): State<Arc<AdminState>>, Query(p): Query<PageParams>) -> Html<String> {
    shell("Configurazione", "/configurazione", &render(&state, &p), None)
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

pub async fn save(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(mut f): Form<HashMap<String, String>>) -> Response {
    let token = f.remove("t").unwrap_or_default();
    if let Err(r) = check_post(&state, &headers, &token) {
        return r;
    }
    let path = state.config_file();
    let result = (|| -> anyhow::Result<()> {
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let new = form::apply(&old, &f)?;
        if new == old {
            return Ok(());
        }
        form::write(&path, &new)?;
        state.reload_config();
        Ok(())
    })();
    match result {
        Ok(()) => Redirect::to("/configurazione?ok=Configurazione+salvata").into_response(),
        Err(e) => Redirect::to(&format!("/configurazione?err={}", enc(&format!("Non salvata: {e:#}")))).into_response(),
    }
}
