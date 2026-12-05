//! Pulizia: pagine e siti che non rispondono (in osservazione), rimozioni
//! recenti, rimozione o conferma a mano. Le pagine tolte escono dai risultati
//! alla prossima ricostruzione dell'indice.

use super::layout::{check_post, flash, fmt_time, shell, token_field};
use super::{data, AdminState};
use crate::web::{esc, fmt_int};
use anyhow::Result;
use axum::extract::{Form, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Redirect, Response};
use rusqlite::{params, Connection};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize, Default)]
pub struct PageParams {
    ok: Option<String>,
    err: Option<String>,
}

struct Watched {
    id: i64,
    url: String,
    fails: i64,
    last: i64,
}

fn watched_pages(c: &Connection) -> Result<Vec<Watched>> {
    let mut st = c.prepare(
        "SELECT p.url_id, p.final_url, p.fail_count, p.last_fail FROM pages p WHERE p.fail_count > 0
         ORDER BY p.fail_count DESC, p.last_fail DESC LIMIT 200",
    )?;
    let rows = st.query_map([], |r| Ok(Watched { id: r.get(0)?, url: r.get(1)?, fails: r.get(2)?, last: r.get(3)? }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn watched_sites(c: &Connection) -> Result<Vec<(String, i64, i64, String)>> {
    let mut st = c.prepare("SELECT host, fails, last_fail, status FROM host_health ORDER BY status, fails DESC LIMIT 200")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn removed(c: &Connection) -> Result<Vec<(String, String, i64)>> {
    let mut st = c.prepare("SELECT url, reason, at FROM removed ORDER BY at DESC LIMIT 100")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn action(state: &AdminState, what: &str, key: &str, label: &str, class: &str) -> String {
    format!(
        r#"<form method="post" action="/pulizia">{}<input type="hidden" name="what" value="{what}"><input type="hidden" name="key" value="{}"><button class="btn small {class}" type="submit">{label}</button></form>"#,
        token_field(state),
        esc(key)
    )
}

pub async fn page(State(state): State<Arc<AdminState>>, Query(p): Query<PageParams>) -> Html<String> {
    let conn = data::open_ro(&state.crawl_db()).ok().flatten();
    let has_tables = conn.as_ref().is_some_and(|c| c.prepare("SELECT 1 FROM removed LIMIT 1").is_ok());
    let (pages, sites, gone) = match (&conn, has_tables) {
        (Some(c), true) => (watched_pages(c).unwrap_or_default(), watched_sites(c).unwrap_or_default(), removed(c).unwrap_or_default()),
        _ => (vec![], vec![], vec![]),
    };
    let cfg = crate::config::current();
    let r = &cfg.refresh;
    let mut prow = String::new();
    for w in &pages {
        let next = w.last + r.failure_spacing_hours * 3600;
        prow.push_str(&format!(
            r#"<tr><td><a href="{}" rel="noopener noreferrer">{}</a></td><td class="n">{} / {}</td><td>{}</td><td>{}</td><td class="act">{}{}</td></tr>"#,
            esc(&w.url), esc(&w.url), w.fails, r.failures_before_removal, fmt_time(w.last), fmt_time(next),
            action(&state, "page_keep", &w.id.to_string(), "Tieni", ""),
            action(&state, "page_remove", &w.id.to_string(), "Togli ora", "danger"),
        ));
    }
    let mut srow = String::new();
    for (host, fails, last, status) in &sites {
        let acts = if status == "osservato" {
            action(&state, "site_keep", host, "Tieni", "") + &action(&state, "site_remove", host, "Togli ora", "danger")
        } else {
            String::new()
        };
        srow.push_str(&format!(
            r#"<tr><td><a href="/sito?h={}">{}</a></td><td class="n">{} / {}</td><td>{}</td><td><span class="st st-{}">{}</span></td><td class="act">{acts}</td></tr>"#,
            url::form_urlencoded::byte_serialize(host.as_bytes()).collect::<String>(), esc(host), fails,
            r.site_failures_before_removal, fmt_time(*last), if status == "osservato" { "in-attesa" } else { "esclusa" }, esc(status),
        ));
    }
    let mut grow = String::new();
    for (u, reason, at) in &gone {
        grow.push_str(&format!(r#"<tr><td>{}</td><td>{}</td><td>{}</td></tr>"#, esc(u), esc(reason), fmt_time(*at)));
    }
    let table = |rows: &str, head: &str, empty: &str| {
        if rows.is_empty() {
            format!(r#"<p class="sub">{empty}</p>"#)
        } else {
            format!(r#"<div class="scroll"><table class="grid"><thead><tr>{head}</tr></thead><tbody>{rows}</tbody></table></div>"#)
        }
    };
    let body = format!(
        r#"<h1>Pulizia</h1>{}
<p class="lead">L'aggiornamento ricontrolla le pagine scaricate da più di {} giorni. Una pagina che risponde 404 o 410 si toglie subito; una che non risponde si toglie dopo {} tentativi falliti distanziati di almeno {} ore; un sito intero irraggiungibile dopo {} tentativi. Le pagine tolte escono dai risultati alla prossima ricostruzione dell'indice.</p>
<form method="post" action="/lavori/avvia">{}<input type="hidden" name="kind" value="aggiorna"><input type="hidden" name="then_index" value="1"><button class="btn primary" type="submit">Avvia l'aggiornamento (poi ricostruisce l'indice)</button></form>
<div class="cards" style="margin-top:18px">
<section class="card wide"><h2>Pagine in osservazione <small class="muted">{}</small></h2>{}</section>
<section class="card wide"><h2>Siti in osservazione <small class="muted">{}</small></h2>{}</section>
<section class="card wide"><h2>Rimosse di recente</h2>{}</section></div>"#,
        flash(p.ok.as_deref(), p.err.as_deref()),
        r.older_than_days, r.failures_before_removal, r.failure_spacing_hours, r.site_failures_before_removal,
        token_field(&state),
        fmt_int(pages.len() as u64),
        table(&prow, "<th>Pagina</th><th class=\"n\">Tentativi</th><th>Ultimo fallimento</th><th>Prossimo tentativo utile</th><th></th>", "Nessuna pagina in osservazione."),
        fmt_int(sites.len() as u64),
        table(&srow, "<th>Sito</th><th class=\"n\">Tentativi</th><th>Ultimo fallimento</th><th>Stato</th><th></th>", "Nessun sito in osservazione."),
        table(&grow, "<th>Indirizzo</th><th>Motivo</th><th>Quando</th>", "Nessuna pagina rimossa."),
    );
    shell("Pulizia", "/pulizia", &body, None)
}

#[derive(Deserialize)]
pub struct ActionForm {
    t: String,
    what: String,
    key: String,
}

fn apply(state: &AdminState, what: &str, key: &str) -> Result<&'static str> {
    let mut conn = crate::store::open(&state.crawl_db())?;
    let tx = conn.transaction()?;
    let msg = match what {
        "page_keep" => {
            tx.execute("UPDATE pages SET fail_count = 0, last_fail = 0 WHERE url_id = ?1", params![key.parse::<i64>()?])?;
            "Pagina tenuta: i tentativi falliti ripartono da zero"
        }
        "page_remove" => {
            crate::cleanup::remove_page(&tx, key.parse()?, "tolta a mano")?;
            "Pagina tolta: sparirà dai risultati alla prossima ricostruzione dell'indice"
        }
        "site_keep" => {
            tx.execute("DELETE FROM host_health WHERE host = ?1", params![key])?;
            "Sito tenuto: i tentativi falliti ripartono da zero"
        }
        "site_remove" => {
            crate::cleanup::host_failed(&tx, key, 0, 0)?;
            "Sito tolto con tutte le sue pagine"
        }
        _ => anyhow::bail!("azione sconosciuta"),
    };
    tx.commit()?;
    Ok(msg)
}

pub async fn act(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<ActionForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let enc = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
    match apply(&state, &f.what, &f.key) {
        Ok(m) => Redirect::to(&format!("/pulizia?ok={}", enc(m))).into_response(),
        Err(e) => Redirect::to(&format!("/pulizia?err={}", enc(&e.to_string()))).into_response(),
    }
}
