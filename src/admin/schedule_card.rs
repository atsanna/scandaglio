// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Riquadro «Pianificazione» nella pagina Crawl e indice: per ogni lavoro quando
//! è pianificato, il prossimo avvio e l'ultimo; si modifica in Configurazione.

use super::schedule::{last_runs, next, tz, when, Next, DAYS, PLANNED};
use super::AdminState;
use crate::i18n::L;
use crate::web::esc;
use chrono::{Datelike, Utc};

/// Ora (testo) e giorni scritti nella configurazione per un lavoro.
fn raw(key: &str) -> (String, Vec<String>) {
    let s = crate::config::current().schedule.clone();
    let (at, days) = match key {
        "crawl" => (s.crawl_at, s.crawl_days),
        "refresh" => (s.refresh_at, s.refresh_days),
        "vectors" => (s.vectors_at, s.vectors_days),
        "images" => (s.images_at, s.images_days),
        "quality" => (s.quality_at, s.quality_days),
        "maps" => (s.maps_at, s.maps_days),
        "backup" => (s.backup_at, s.backup_days),
        _ => (s.lists_at, s.lists_days),
    };
    (at.trim().to_string(), days.iter().map(|d| d.trim().to_lowercase()).collect())
}

/// Menu dell'ora: «non pianificato» e ogni mezz'ora (più l'ora scritta, se diversa).
fn time_select(l: L, key: &str, at: &str) -> String {
    let mut times: Vec<String> = (0..48).map(|i| format!("{:02}:{:02}", i / 2, (i % 2) * 30)).collect();
    if !at.is_empty() && !times.iter().any(|t| t == at) {
        times.push(at.to_string());
        times.sort();
    }
    let mut h = format!(r#"<select name="{key}_at" aria-label="{}"><option value="">{}</option>"#, esc(l.t("admin.schedule.col_plan")), l.t("admin.schedule.off"));
    for t in times {
        h.push_str(&format!(r#"<option value="{t}"{}>{t}</option>"#, if t == at { " selected" } else { "" }));
    }
    h + "</select>"
}

/// Giorni come caselline (nessuna scelta = tutti i giorni).
fn day_boxes(l: L, key: &str, days: &[String]) -> String {
    DAYS.iter()
        .map(|d| {
            let name = l.t(&format!("admin.choice.day_{d}"));
            let short: String = name.chars().take(3).collect();
            format!(
                r#"<label class="day" title="{}"><input type="checkbox" name="{key}_days" value="{d}"{}><span>{}</span></label>"#,
                esc(name),
                if days.iter().any(|x| x == d) { " checked" } else { "" },
                esc(&short)
            )
        })
        .collect()
}

pub fn card(state: &AdminState, l: L) -> String {
    let last = last_runs(&state.ctx);
    let now = Utc::now();
    let mut rows = String::new();
    for p in &PLANNED {
        let name = l.t(&format!("admin.schedule.job_{}", p.key));
        let (at, days) = raw(p.key);
        let nxt = match when(p.key).and_then(|_| next(p.key, now, super::schedule::done_day(&last, p.key))) {
            Some(Next::Due) => l.t("admin.schedule.due").to_string(),
            Some(Next::At(at)) => {
                let wd = l.t(&format!("admin.choice.day_{}", DAYS[at.weekday().num_days_from_monday() as usize]));
                format!("{wd} {} {}", at.day(), at.format("%H:%M"))
            }
            None => "—".to_string(),
        };
        let done = last.get(p.key).cloned().unwrap_or_else(|| "—".into());
        rows.push_str(&format!(
            r#"<tr><td>{}</td><td>{}</td><td class="days">{}</td><td>{}</td><td>{}</td></tr>"#,
            esc(name),
            time_select(l, p.key, &at),
            day_boxes(l, p.key, &days),
            esc(&nxt),
            esc(&done)
        ));
    }
    format!(
        r#"<section class="card wide"><h2>{}</h2><p class="sub">{}</p>
<form method="post" action="/lavori/pianificazione">{}<table class="tbl sched"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>{rows}</tbody></table>
<p class="sub">{}</p><p><button class="btn primary" type="submit">{}</button> <a class="btn" href="/configurazione#schedule">{}</a></p></form></section>"#,
        l.t("admin.schedule.title"),
        l.f("admin.schedule.lead", &[("tz", &tz().name())]),
        super::layout::token_field(state),
        l.t("admin.schedule.col_job"),
        l.t("admin.schedule.col_time"),
        l.t("admin.schedule.col_days"),
        l.t("admin.schedule.col_next"),
        l.t("admin.schedule.col_last"),
        l.t("admin.schedule.days_note"),
        l.t("admin.schedule.save"),
        l.t("admin.schedule.edit"),
    )
}

/// Salva orari e giorni scelti nel riquadro.
pub async fn save(
    axum::extract::State(state): axum::extract::State<std::sync::Arc<AdminState>>,
    headers: axum::http::HeaderMap,
    axum::Form(pairs): axum::Form<Vec<(String, String)>>,
) -> axum::response::Response {
    let get = |k: &str| pairs.iter().filter(|(n, _)| n == k).map(|(_, v)| v.trim().to_string()).collect::<Vec<_>>();
    if let Err(r) = super::layout::check_post(&state, &headers, get("t").first().map(String::as_str).unwrap_or("")) {
        return r;
    }
    let mut form = std::collections::HashMap::new();
    for p in &PLANNED {
        let at = get(&format!("{}_at", p.key)).into_iter().next().unwrap_or_default();
        if !at.is_empty() && chrono::NaiveTime::parse_from_str(&at, "%H:%M").is_err() {
            return super::ui::redirect("/lavori", "err", &super::ui::msg("cfg_not_saved", &[("e", &at)]));
        }
        let days: Vec<String> = get(&format!("{}_days", p.key)).into_iter().filter(|d| DAYS.contains(&d.as_str())).collect();
        form.insert(format!("schedule.{}_at", p.key), at);
        form.insert(format!("schedule.{}_days", p.key), days.join("\n"));
    }
    let before: Vec<(String, Vec<String>)> = PLANNED.iter().map(|p| raw(p.key)).collect();
    let path = state.config_file();
    let result = (|| -> anyhow::Result<()> {
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let new = crate::config::form::apply(&old, &form)?;
        if new != old {
            crate::config::form::write(&path, &new)?;
            state.reload_config();
            // Gli orari cambiati, se oggi sono già passati, partono da domani.
            for (p, old) in PLANNED.iter().zip(&before) {
                if raw(p.key) != *old {
                    super::schedule::skip_today_if_passed(&state.ctx, p.key);
                }
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => super::ui::redirect("/lavori", "ok", "schedule_saved"),
        Err(e) => super::ui::redirect("/lavori", "err", &super::ui::msg("cfg_not_saved", &[("e", &format!("{e:#}"))])),
    }
}
