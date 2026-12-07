// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Configuration page: all the options of scandaglio.toml, with their
//! explanation, editable. The file is rewritten keeping comments and
//! formatting; the public server applies the new values within a few
//! seconds, jobs from their next start.

use super::layout::{check_post, flash, shell, token_field};
use super::ui::{msg, redirect, Ui};
use super::AdminState;
use crate::config::form::{self, Kind};
use crate::i18n::L;
use crate::web::esc;
use axum::extract::{Form, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, Response};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Deserialize, Default)]
pub struct PageParams {
    ok: Option<String>,
    err: Option<String>,
}

/// Section name in the catalog: "general" for the options at the top of the file.
fn section_key(name: &str) -> &str {
    if name.is_empty() { "general" } else { name }
}

/// Title of each section and when its values take effect.
fn section_info(l: L, name: &str) -> (&'static str, &'static str) {
    let key = section_key(name);
    match (l.try_t(&format!("admin.cfgsec.{key}.title")), l.try_t(&format!("admin.cfgsec.{key}.when"))) {
        (Some(title), Some(when)) => (title, when),
        _ => (l.t("admin.cfgsec.other.title"), l.t("admin.cfgsec.other.when")),
    }
}

/// Explanation of an option: from the catalog if present, otherwise the comment in the example file.
fn help(l: L, section: &str, f: &form::Field) -> String {
    match l.try_t(&format!("admin.cfg.{}.{}", section_key(section), f.key)) {
        Some(h) => h.to_string(),
        None => f.help.clone(),
    }
}

fn input(l: L, f: &form::Field) -> String {
    if f.kind != Kind::Secret {
        if let Some(c) = super::choices::for_field(l, &f.name) {
            return super::choices::render(&f.name, &f.value, &c);
        }
    }
    let name = esc(&f.name);
    let v = esc(&f.value);
    match f.kind {
        Kind::Bool => {
            let on = f.value == "true";
            format!(
                r#"<select name="{name}" id="{name}"><option value="true"{}>{}</option><option value="false"{}>{}</option></select>"#,
                if on { " selected" } else { "" },
                l.t("admin.config.yes"),
                if on { "" } else { " selected" },
                l.t("admin.config.no")
            )
        }
        Kind::Int => format!(r#"<input type="number" step="1" name="{name}" id="{name}" value="{v}">"#),
        Kind::Float => format!(r#"<input type="number" step="any" name="{name}" id="{name}" value="{v}">"#),
        Kind::Text => format!(r#"<input type="text" name="{name}" id="{name}" value="{v}" spellcheck="false">"#),
        Kind::Secret => {
            let ph = if f.secret_set { l.t("admin.config.secret_set") } else { l.t("admin.config.secret_unset") };
            format!(r#"<input type="password" name="{name}" id="{name}" value="" placeholder="{ph}" autocomplete="off" spellcheck="false">"#)
        }
        Kind::List => format!(r#"<textarea name="{name}" id="{name}" rows="{}" spellcheck="false">{v}</textarea>"#, f.value.lines().count().clamp(2, 8)),
    }
}

fn render(state: &AdminState, l: L, p: &PageParams) -> String {
    let path = state.config_file();
    let shown = path.display().to_string();
    let title = l.t("admin.nav.config");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let sections = match form::describe(&text) {
        Ok(s) => s,
        Err(e) => {
            let m = l.f("admin.config.unreadable", &[("path", &shown), ("e", &e)]);
            return format!(r#"<h1>{title}</h1><p class="flash err">{}</p>"#, esc(&m));
        }
    };
    let mut h = format!(
        r#"<h1>{title}</h1>{}<p class="lead">{}</p>{}<form method="post" class="cfg">{}"#,
        flash(l, p.ok.as_deref(), p.err.as_deref()),
        l.f("admin.config.lead", &[("path", &format!("<code>{}</code>", esc(&shown)))]),
        super::gpu_card::card(l),
        token_field(state)
    );
    for s in &sections {
        let (stitle, when) = section_info(l, &s.name);
        let id = if s.name.is_empty() { "generale" } else { s.name.as_str() };
        h.push_str(&format!(
            r#"<details class="cfgsec" id="{id}"><summary><span>{stitle}</span><small>{}</small><em>{}</em></summary>"#,
            esc(&s.name),
            l.f("admin.config.effect", &[("when", &when)])
        ));
        for f in &s.fields {
            let changed = if f.value != f.default { format!(r#" <span class="tag">{}</span>"#, l.t("admin.config.changed")) } else { String::new() };
            h.push_str(&format!(
                r#"<div class="cfgrow"><label for="{}"><code>{}</code>{changed}<span class="help">{}</span></label>{}</div>"#,
                esc(&f.name),
                esc(&f.key),
                esc(&help(l, &s.name, f)),
                input(l, f)
            ));
        }
        h.push_str("</details>");
    }
    h.push_str(&format!(
        r#"<div class="cfgsave"><button type="submit">{}</button><span>{}</span></div></form>"#,
        l.t("admin.config.save"),
        l.t("admin.config.save_note")
    ));
    // With #section in the URL (links from other pages) the section opens already expanded.
    h.push_str(r#"<script>{const d=location.hash&&document.getElementById(decodeURIComponent(location.hash.slice(1)));if(d&&d.tagName==="DETAILS"){d.open=true;d.scrollIntoView({block:"start"})}}</script>"#);
    h
}

pub async fn page(State(state): State<Arc<AdminState>>, headers: HeaderMap, Query(p): Query<PageParams>) -> Html<String> {
    let ui = Ui::from(&headers);
    shell(&ui, ui.l.t("admin.nav.config"), "/config", &render(&state, ui.l, &p), None)
}

pub async fn save(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(pairs): Form<Vec<(String, String)>>) -> Response {
    // Multiple choices arrive as several fields with the same name: one line each.
    let mut f: HashMap<String, String> = HashMap::new();
    for (k, v) in pairs {
        f.entry(k).and_modify(|e| {
            e.push('\n');
            e.push_str(&v);
        }).or_insert(v);
    }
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
        Ok(()) => redirect("/config", "ok", "cfg_saved"),
        Err(e) => redirect("/config", "err", &msg("cfg_not_saved", &[("e", &format!("{e:#}"))])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The catalog's English help texts must stay identical to the comments of the example
    /// file (scandaglio.toml is commented in English); the other languages are their translation.
    #[test]
    fn help_matches_example_file() {
        let it = L::get("en");
        for s in form::describe("").unwrap() {
            assert!(it.try_t(&format!("admin.cfgsec.{}.title", section_key(&s.name))).is_some(), "section {} has no title", s.name);
            for f in &s.fields {
                let key = format!("admin.cfg.{}.{}", section_key(&s.name), f.key);
                match it.try_t(&key) {
                    Some(h) => assert_eq!(h, f.help, "{key} differs from the comment in scandaglio.toml"),
                    None => assert!(f.help.is_empty(), "{key} missing from the catalog"),
                }
            }
        }
    }
}
