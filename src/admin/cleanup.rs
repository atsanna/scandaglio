// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Pulizia: pagine e siti che non rispondono (in osservazione), rimozioni
//! recenti, rimozione o conferma a mano. Le pagine tolte escono dai risultati
//! alla prossima ricostruzione dell'indice.

use super::format::{int, time};
use super::layout::{check_post, flash, shell, token_field};
use super::ui::{self, redirect, Ui};
use super::{data, AdminState};
use crate::i18n::L;
use crate::web::esc;
use anyhow::Result;
use axum::extract::{Form, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, Response};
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

/// Tabella con intestazioni, o il messaggio se non ci sono righe.
fn table(l: L, rows: &str, heads: &[&str], empty: &str) -> String {
    if rows.is_empty() {
        return format!(r#"<p class="sub">{}</p>"#, l.t(&format!("admin.cleanup.{empty}")));
    }
    let head: String = heads
        .iter()
        .map(|h| match h.strip_suffix(":n") {
            Some(k) => format!(r#"<th class="n">{}</th>"#, l.t(&format!("admin.cleanup.th_{k}"))),
            None if h.is_empty() => "<th></th>".to_string(),
            None => format!("<th>{}</th>", l.t(&format!("admin.cleanup.th_{h}"))),
        })
        .collect();
    format!(r#"<div class="scroll"><table class="grid"><thead><tr>{head}</tr></thead><tbody>{rows}</tbody></table></div>"#)
}

pub async fn page(State(state): State<Arc<AdminState>>, headers: HeaderMap, Query(p): Query<PageParams>) -> Html<String> {
    let ui = Ui::from(&headers);
    let l = ui.l;
    let t = |k: &str| l.t(&format!("admin.cleanup.{k}"));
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
            esc(&w.url), esc(&w.url), w.fails, r.failures_before_removal, time(w.last, l), time(next, l),
            action(&state, "page_keep", &w.id.to_string(), t("keep"), ""),
            action(&state, "page_remove", &w.id.to_string(), t("remove_now"), "danger"),
        ));
    }
    let mut srow = String::new();
    for (host, fails, last, status) in &sites {
        let acts = if status == "osservato" {
            action(&state, "site_keep", host, t("keep"), "") + &action(&state, "site_remove", host, t("remove_now"), "danger")
        } else {
            String::new()
        };
        srow.push_str(&format!(
            r#"<tr><td><a href="/sito?h={}">{}</a></td><td class="n">{} / {}</td><td>{}</td><td><span class="st st-{}">{}</span></td><td class="act">{acts}</td></tr>"#,
            url::form_urlencoded::byte_serialize(host.as_bytes()).collect::<String>(), esc(host), fails,
            r.site_failures_before_removal, time(*last, l), if status == "osservato" { "in-attesa" } else { "esclusa" },
            esc(&ui::stored(l, "host", status)),
        ));
    }
    let mut grow = String::new();
    for (u, reason, at) in &gone {
        grow.push_str(&format!(r#"<tr><td>{}</td><td>{}</td><td>{}</td></tr>"#, esc(u), esc(&ui::removal_reason(l, reason)), time(*at, l)));
    }
    let title = l.t("admin.nav.cleanup");
    let body = format!(
        r#"<h1>{title}</h1>{}
<p class="lead">{}</p>
<form method="post" action="/lavori/avvia">{}<input type="hidden" name="kind" value="aggiorna"><input type="hidden" name="then_index" value="1"><button class="btn primary" type="submit">{}</button></form>
<div class="cards" style="margin-top:18px">
<section class="card wide"><h2>{} <small class="muted">{}</small></h2>{}</section>
<section class="card wide"><h2>{} <small class="muted">{}</small></h2>{}</section>
<section class="card wide"><h2>{}</h2>{}</section></div>"#,
        flash(l, p.ok.as_deref(), p.err.as_deref()),
        l.f(
            "admin.cleanup.lead",
            &[
                ("days", &r.older_than_days),
                ("fails", &r.failures_before_removal),
                ("hours", &r.failure_spacing_hours),
                ("site_fails", &r.site_failures_before_removal)
            ]
        ),
        token_field(&state),
        t("start"),
        t("pages_title"),
        int(pages.len() as u64, l),
        table(l, &prow, &["page", "attempts:n", "last_fail", "next", ""], "no_pages"),
        t("sites_title"),
        int(sites.len() as u64, l),
        table(l, &srow, &["site", "attempts:n", "last_fail", "status", ""], "no_sites"),
        t("removed_title"),
        table(l, &grow, &["url", "reason", "when"], "no_removed"),
    );
    shell(&ui, title, "/pulizia", &body, None)
}

#[derive(Deserialize)]
pub struct ActionForm {
    t: String,
    what: String,
    key: String,
}

/// Esegue l'azione; restituisce la chiave del messaggio di esito.
fn apply(state: &AdminState, what: &str, key: &str) -> Result<&'static str> {
    let mut conn = crate::store::open(&state.crawl_db())?;
    let tx = conn.transaction()?;
    let msg = match what {
        "page_keep" => {
            tx.execute("UPDATE pages SET fail_count = 0, last_fail = 0 WHERE url_id = ?1", params![key.parse::<i64>()?])?;
            "cleanup_page_kept"
        }
        "page_remove" => {
            crate::cleanup::remove_page(&tx, key.parse()?, "tolta a mano")?;
            "cleanup_page_removed"
        }
        "site_keep" => {
            tx.execute("DELETE FROM host_health WHERE host = ?1", params![key])?;
            "cleanup_site_kept"
        }
        "site_remove" => {
            crate::cleanup::host_failed(&tx, key, 0, 0)?;
            "cleanup_site_removed"
        }
        _ => return Ok("cleanup_unknown"),
    };
    tx.commit()?;
    Ok(msg)
}

pub async fn act(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<ActionForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    match apply(&state, &f.what, &f.key) {
        Ok("cleanup_unknown") => redirect("/pulizia", "err", "cleanup_unknown"),
        Ok(m) => redirect("/pulizia", "ok", m),
        Err(e) => redirect("/pulizia", "err", &e.to_string()),
    }
}
