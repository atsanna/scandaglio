// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Scheda «Pacchetti di mappe» nella pagina Crawl e indice: scelta dei paesi
//! (maps.packages) con lo stato di ognuno; salvando parte lo scaricamento, che
//! aggiunge i pacchetti nuovi e toglie quelli non più scelti.

use crate::admin::format::bytes;
use crate::admin::jobs::Lane;
use crate::admin::layout::{check_post, token_field};
use crate::admin::ui::{msg, redirect};
use crate::admin::AdminState;
use crate::config::form;
use crate::i18n::L;
use crate::maps::packages::{self, CATALOG};
use crate::web::esc;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use std::collections::HashMap;
use std::sync::Arc;

fn size(path: &std::path::Path) -> Option<u64> {
    std::fs::metadata(path).map(|m| m.len()).ok()
}

pub fn card(state: &AdminState, l: L, busy: bool) -> String {
    let data = &state.ctx.data;
    let cfg = crate::config::current();
    let chosen = &cfg.maps.packages;
    let mut opts = String::new();
    for p in CATALOG {
        let on = chosen.iter().any(|c| c.eq_ignore_ascii_case(p.code));
        let status = match (size(&packages::file(data, p.code)), on) {
            (Some(b), true) => l.f("admin.maps.st_have", &[("size", &bytes(b, l))]),
            (Some(_), false) => l.t("admin.maps.st_drop").to_string(),
            (None, true) => l.t("admin.maps.st_new").to_string(),
            (None, false) => String::new(),
        };
        let sat = size(&crate::maps::satellite::file(data, p.code)).map(|b| l.f("admin.maps.st_sat", &[("size", &bytes(b, l))])).unwrap_or_default();
        let addr = size(&crate::maps::addresses::file(data, p.code)).map(|b| l.f("admin.maps.st_addr", &[("size", &bytes(b, l))])).unwrap_or_default();
        let dem = size(&crate::maps::terrain::file(data, p.code)).map(|b| l.f("admin.maps.st_dem", &[("size", &bytes(b, l))])).unwrap_or_default();
        let label = format!("{} ({}){}{sat}{addr}{dem}", l.t(&format!("country.{}", p.code)), p.code, if status.is_empty() { String::new() } else { format!(" — {status}") });
        opts.push_str(&format!(r#"<option value="{}"{}>{}</option>"#, p.code, if on { " selected" } else { "" }, esc(&label)));
    }
    let world = size(&packages::file(data, packages::WORLD)).map_or_else(|| l.t("admin.maps.st_new").to_string(), |b| bytes(b, l));
    let places = size(&crate::maps::dir(data).join("places.db")).map_or_else(|| l.t("admin.maps.st_new").to_string(), |b| bytes(b, l));
    let button = if busy {
        format!(r#"<button class="btn primary" type="submit" disabled>{}</button> <span class="muted small">{}</span>"#, l.t("admin.maps.save"), l.t("admin.maps.busy"))
    } else {
        format!(r#"<button class="btn primary" type="submit">{}</button>"#, l.t("admin.maps.save"))
    };
    format!(
        r#"<section class="card wide"><h2>{}</h2><p class="sub">{}</p>
<form class="stack-form" method="post" action="/lavori/mappe">{}
<label for="maps-packages">{}</label><input type="hidden" name="p" value=""><select id="maps-packages" name="p" multiple size="10">{opts}</select>
<p class="muted small">{}</p>
<label class="check"><input type="checkbox" name="sat" value="1"{}> {}</label>
<label class="check"><input type="checkbox" name="rifai" value="1"> {}</label>
{button}</form></section>"#,
        l.t("admin.maps.title"),
        l.f("admin.maps.lead", &[("max", &cfg.maps.max_zoom), ("world", &cfg.maps.world_max_zoom)]),
        token_field(state),
        l.t("admin.maps.label"),
        l.f("admin.maps.status", &[("world", &world), ("places", &places)]),
        if cfg.maps.satellite { " checked" } else { "" },
        l.t("admin.maps.sat"),
        l.t("admin.maps.refresh"),
    )
}

pub async fn save(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(pairs): Form<Vec<(String, String)>>) -> Response {
    let get = |k: &str| pairs.iter().filter(|(n, _)| n == k).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
    if let Err(r) = check_post(&state, &headers, get("t").first().copied().unwrap_or("")) {
        return r;
    }
    let codes: Vec<&str> = get("p").into_iter().filter_map(|c| packages::find(c).map(|p| p.code)).collect();
    let path = state.config_file();
    let saved = (|| -> anyhow::Result<()> {
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let sat = if get("sat").is_empty() { "false" } else { "true" };
        let new = form::apply(&old, &HashMap::from([("maps.packages".to_string(), codes.join("\n")), ("maps.satellite".to_string(), sat.to_string())]))?;
        if new != old {
            form::write(&path, &new)?;
            state.reload_config();
        }
        Ok(())
    })();
    if let Err(e) = saved {
        return redirect("/lavori", "err", &msg("cfg_not_saved", &[("e", &format!("{e:#}"))]));
    }
    let mut args = vec!["mappe".to_string()];
    if !get("rifai").is_empty() {
        args.push("--rifai".into());
    }
    let mut jobs = state.jobs.lock().unwrap();
    jobs.poll(&state.ctx);
    if jobs.busy(Lane::Background) {
        return redirect("/lavori", "err", "job_busy");
    }
    match jobs.spawn(&state.ctx, Lane::Background, "maps", &args, crate::admin::jobs::Then::Nothing) {
        Ok(()) => Redirect::to("/lavori").into_response(),
        Err(e) => redirect("/lavori", "err", &e.to_string()),
    }
}
