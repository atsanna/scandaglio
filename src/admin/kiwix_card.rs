// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Scheda «Contenuti di Kiwix» nella pagina Crawl e indice: dal catalogo di
//! Kiwix (filtrato per lingua e progetto, con due menu) si scelgono i pacchetti
//! da importare (kiwix.packages); salvando parte il lavoro «scandaglio kiwix»
//! (scarica, importa, toglie i non scelti) e poi l'aggiornamento dell'indice.

use crate::admin::format::{bytes, int};
use crate::admin::jobs::{Lane, Then};
use crate::admin::layout::{check_post, token_field};
use crate::admin::ui::{msg, redirect};
use crate::admin::AdminState;
use crate::config::form;
use crate::i18n::L;
use crate::kiwix::{Catalog, Entry, State, PROJECTS};
use crate::text::iso3_to_2;
use crate::web::esc;
use axum::extract::State as AxState;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Nome della lingua di una voce del catalogo (ISO 639-3), nella lingua dell'interfaccia.
fn lang_label(l: L, iso3: &str) -> String {
    let two = iso3_to_2(iso3);
    if two == iso3 {
        return iso3.to_string();
    }
    format!("{} ({two})", crate::admin::ui::lang_name(l, two))
}

fn flavour_label(l: L, f: &str) -> &'static str {
    l.t(&format!("admin.kiwix.fl_{}", if f.is_empty() { "full" } else { f }))
}

fn label(l: L, e: &Entry, status: &str) -> String {
    let s = format!(
        "{} · {} · {} — {} · {} · {}",
        e.title,
        lang_label(l, &e.lang),
        flavour_label(l, &e.flavour),
        bytes(e.size, l),
        l.f("admin.kiwix.articles", &[("n", &int(e.articles, l))]),
        e.date
    );
    if status.is_empty() { s } else { format!("{s} — {status}") }
}

/// Stato di un pacchetto scelto: importato, versione nuova, da importare.
fn status(l: L, e: &Entry, st: &State) -> String {
    match st.packages.get(&e.key()) {
        Some(i) if i.version == e.version() => l.f("admin.kiwix.st_have", &[("n", &int(i.pages as u64, l)), ("v", &i.version)]),
        Some(i) => l.f("admin.kiwix.st_newer", &[("old", &i.version), ("new", &e.version())]),
        None => l.t("admin.kiwix.st_new").to_string(),
    }
}

fn options(list: &[(String, String)], selected: &str) -> String {
    list.iter().map(|(v, t)| format!(r#"<option value="{}"{}>{}</option>"#, esc(v), if v == selected { " selected" } else { "" }, esc(t))).collect()
}

pub fn card(state: &AdminState, l: L, busy: bool, lang: Option<&str>, project: Option<&str>) -> String {
    let data = &state.ctx.data;
    let cfg = crate::config::current();
    let chosen: Vec<String> = cfg.kiwix.packages.iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    let t = |k: &str| l.t(&format!("admin.kiwix.{k}"));
    let head = format!(r#"<section class="card wide" id="kiwix"><h2>{}</h2><p class="sub">{}</p>"#, t("title"), t("lead"));
    let Some(catalog) = Catalog::load(data) else {
        return format!(
            r#"{head}<form method="post" action="/lavori/kiwix/catalogo">{}<p class="muted">{}</p><button class="btn" type="submit">{}</button></form></section>"#,
            token_field(state),
            t("no_catalog"),
            t("load_catalog")
        );
    };
    let st = State::load(data);
    // Lingue del catalogo (con nome), la lingua dell'interfaccia di serie.
    let mut langs: BTreeMap<String, String> = BTreeMap::new();
    for e in &catalog.entries {
        langs.entry(e.lang.clone()).or_insert_with(|| lang_label(l, &e.lang));
    }
    let mut langs: Vec<(String, String)> = langs.into_iter().collect();
    langs.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    let ui_lang = catalog.entries.iter().find(|e| iso3_to_2(&e.lang) == l.code()).map(|e| e.lang.clone()).unwrap_or_else(|| "eng".into());
    let lang = lang.filter(|v| langs.iter().any(|(c, _)| c == v)).map(str::to_string).unwrap_or(ui_lang);
    let projects: Vec<(String, String)> = PROJECTS.iter().filter(|p| catalog.entries.iter().any(|e| e.category == **p)).map(|p| (p.to_string(), t(&format!("pr_{p}")).to_string())).collect();
    let project = project.filter(|v| PROJECTS.contains(v)).unwrap_or("wikipedia").to_string();
    // Pacchetti del filtro, più quelli già scelti (restano selezionati).
    let mut opts = String::new();
    let mut shown = Vec::new();
    for e in catalog.entries.iter().filter(|e| e.lang == lang && e.category == project) {
        let on = chosen.contains(&e.key());
        let s = if on { status(l, e, &st) } else { String::new() };
        opts.push_str(&format!(r#"<option value="{}"{}>{}</option>"#, esc(&e.key()), if on { " selected" } else { "" }, esc(&label(l, e, &s))));
        shown.push(e.key());
    }
    let mut total = 0u64;
    let mut kept = String::new();
    for k in &chosen {
        let e = catalog.find(k);
        total += e.map_or(0, |e| e.size);
        if shown.contains(k) {
            continue;
        }
        let text = match e {
            Some(e) => label(l, e, &status(l, e, &st)),
            None => format!("{k} — {}", t("st_missing")),
        };
        kept.push_str(&format!(r#"<option value="{}" selected>{}</option>"#, esc(k), esc(&text)));
    }
    let imported: usize = st.packages.values().map(|i| i.pages).sum();
    let summary = l.f("admin.kiwix.summary", &[("n", &chosen.len()), ("size", &bytes(total, l)), ("pages", &int(imported as u64, l))]);
    let button = if busy {
        format!(r#"<button class="btn primary" type="submit" disabled>{}</button> <span class="muted small">{}</span>"#, t("save"), t("busy"))
    } else {
        format!(r#"<button class="btn primary" type="submit">{}</button>"#, t("save"))
    };
    format!(
        r#"{head}
<form class="inline-form" method="get" action="/lavori#kiwix">
<label>{} <select name="kl" onchange="this.form.submit()">{}</select></label>
<label>{} <select name="kp" onchange="this.form.submit()">{}</select></label>
<noscript><button class="btn" type="submit">{}</button></noscript></form>
<form class="stack-form" method="post" action="/lavori/kiwix">{}
<label for="kiwix-packages">{}</label><input type="hidden" name="k" value=""><select id="kiwix-packages" name="k" multiple size="10">{opts}{kept}</select>
<p class="muted small">{summary} · {}</p>
{button}</form>{}</section>"#,
        t("f_lang"),
        options(&langs, &lang),
        t("f_project"),
        options(&projects, &project),
        t("filter"),
        token_field(state),
        t("label"),
        esc(&l.f("admin.kiwix.catalog_date", &[("time", &crate::admin::format::time(catalog.fetched_at, l))])),
        offline_block(state, l, imported, busy),
    )
}

/// Riquadro della modalità offline: stato e pulsante per accenderla o spegnerla.
fn offline_block(state: &AdminState, l: L, imported: usize, busy: bool) -> String {
    let t = |k: &str| l.t(&format!("admin.kiwix.{k}"));
    let on = crate::config::current().kiwix.offline_mode;
    let in_index = state.engine().map(|e| e.stats().offline.docs).unwrap_or(0);
    let text = if on { l.f("admin.kiwix.off_on", &[("n", &int(in_index, l))]) } else { t("off_off").to_string() };
    let note = if imported == 0 {
        format!(r#"<p class="muted small">{}</p>"#, t("off_none"))
    } else if in_index == 0 {
        format!(r#"<p class="muted small">{}</p>"#, t("off_reindex"))
    } else {
        String::new()
    };
    let disabled = if (imported == 0 && !on) || busy { " disabled" } else { "" };
    format!(
        r#"<h3 id="offline">{}</h3><p>{}</p>{note}<form method="post" action="/lavori/kiwix/offline">{}<input type="hidden" name="on" value="{}"><button class="btn{}" type="submit"{disabled}>{}</button></form>"#,
        t("off_title"),
        esc(&text),
        token_field(state),
        if on { "0" } else { "1" },
        if on { "" } else { " primary" },
        if on { t("off_disable") } else { t("off_enable") },
    )
}

#[derive(serde::Deserialize)]
pub struct OfflineForm {
    t: String,
    on: String,
}

/// Accende o spegne la modalità offline; alla prima accensione, se l'indice non
/// ha ancora il contrassegno delle pagine offline, lo ricostruisce.
pub async fn offline(AxState(state): AxState<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<OfflineForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let on = f.on == "1";
    let path = state.config_file();
    let saved = (|| -> anyhow::Result<()> {
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let new = form::apply(&old, &HashMap::from([("kiwix.offline_mode".to_string(), on.to_string())]))?;
        if new != old {
            form::write(&path, &new)?;
            state.reload_config();
        }
        Ok(())
    })();
    if let Err(e) = saved {
        return redirect("/lavori", "err", &msg("cfg_not_saved", &[("e", &format!("{e:#}"))]));
    }
    let imported: usize = State::load(&state.ctx.data).packages.values().map(|i| i.pages).sum();
    let in_index = state.engine().map(|e| e.stats().offline.docs).unwrap_or(0);
    if on && imported > 0 && in_index == 0 {
        let mut jobs = state.jobs.lock().unwrap();
        jobs.poll(&state.ctx);
        if !jobs.busy(Lane::Main) {
            if let Err(e) = jobs.spawn(&state.ctx, Lane::Main, "index", &["index".into()], Then::Vectors) {
                return redirect("/lavori", "err", &e.to_string());
            }
        }
    }
    Redirect::to("/lavori#offline").into_response()
}

pub async fn save(AxState(state): AxState<Arc<AdminState>>, headers: HeaderMap, Form(pairs): Form<Vec<(String, String)>>) -> Response {
    let get = |k: &str| pairs.iter().filter(|(n, _)| n == k).map(|(_, v)| v.trim().to_string()).collect::<Vec<_>>();
    if let Err(r) = check_post(&state, &headers, get("t").first().map(String::as_str).unwrap_or("")) {
        return r;
    }
    // Solo nomi che il catalogo conosce (o già scelti), senza doppioni.
    let catalog = Catalog::load(&state.ctx.data).unwrap_or_default();
    let old = crate::config::current().kiwix.packages.clone();
    let mut keys: Vec<String> = Vec::new();
    for k in get("k").into_iter().filter(|k| !k.is_empty()) {
        if (catalog.find(&k).is_some() || old.contains(&k)) && !keys.contains(&k) {
            keys.push(k);
        }
    }
    let path = state.config_file();
    let saved = (|| -> anyhow::Result<()> {
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let new = form::apply(&old, &HashMap::from([("kiwix.packages".to_string(), keys.join("\n"))]))?;
        if new != old {
            form::write(&path, &new)?;
            state.reload_config();
        }
        Ok(())
    })();
    if let Err(e) = saved {
        return redirect("/lavori", "err", &msg("cfg_not_saved", &[("e", &format!("{e:#}"))]));
    }
    let mut jobs = state.jobs.lock().unwrap();
    jobs.poll(&state.ctx);
    if jobs.busy(Lane::Main) {
        return redirect("/lavori", "err", "job_busy");
    }
    match jobs.spawn(&state.ctx, Lane::Main, "kiwix", &["kiwix".into()], Then::IndexAdd) {
        Ok(()) => Redirect::to("/lavori").into_response(),
        Err(e) => redirect("/lavori", "err", &e.to_string()),
    }
}

#[derive(serde::Deserialize)]
pub struct TokenForm {
    t: String,
}

/// Legge il catalogo di Kiwix (la prima volta, o per averlo di oggi).
pub async fn load_catalog(AxState(state): AxState<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<TokenForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let base = crate::config::current().kiwix.catalog.clone();
    match Catalog::fresh(&state.ctx.data, &base).await {
        Ok(_) => Redirect::to("/lavori#kiwix").into_response(),
        Err(e) => redirect("/lavori", "err", &msg("kiwix_catalog", &[("e", &format!("{e:#}"))])),
    }
}
