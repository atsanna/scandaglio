//! Riquadro «Pianificazione» nella pagina Crawl e indice: per ogni lavoro quando
//! è pianificato, il prossimo avvio e l'ultimo; si modifica in Configurazione.

use super::schedule::{last_runs, next, tz, when, Next, DAYS, PLANNED};
use super::AdminState;
use crate::i18n::L;
use crate::web::esc;
use chrono::{Datelike, Utc};

fn days_text(l: L, days: &[String]) -> String {
    if days.is_empty() || DAYS.iter().all(|d| days.iter().any(|x| x == d)) {
        return l.t("admin.schedule.every_day").to_string();
    }
    DAYS.iter().filter(|d| days.iter().any(|x| x == *d)).map(|d| l.t(&format!("admin.choice.day_{d}"))).collect::<Vec<_>>().join(", ")
}

pub fn card(state: &AdminState, l: L) -> String {
    let last = last_runs(&state.ctx);
    let now = Utc::now();
    let mut rows = String::new();
    for p in &PLANNED {
        let name = l.t(&format!("admin.schedule.job_{}", p.key));
        let (plan, nxt) = match when(p.key) {
            None => (l.t("admin.schedule.off").to_string(), "—".to_string()),
            Some((t, days)) => {
                let plan = l.f("admin.schedule.plan", &[("days", &days_text(l, &days)), ("time", &t.format("%H:%M"))]);
                let nxt = match next(p.key, now, last.get(p.key).map(String::as_str)) {
                    Some(Next::Due) => l.t("admin.schedule.due").to_string(),
                    Some(Next::At(at)) => {
                        let wd = l.t(&format!("admin.choice.day_{}", DAYS[at.weekday().num_days_from_monday() as usize]));
                        format!("{wd} {} {}", at.day(), at.format("%H:%M"))
                    }
                    None => "—".to_string(),
                };
                (plan, nxt)
            }
        };
        let done = last.get(p.key).cloned().unwrap_or_else(|| "—".into());
        rows.push_str(&format!("<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>", esc(name), esc(&plan), esc(&nxt), esc(&done)));
    }
    format!(
        r#"<section class="card wide"><h2>{}</h2><p class="sub">{}</p><table class="tbl"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>{rows}</tbody></table><p><a class="btn" href="/configurazione#schedule">{}</a></p></section>"#,
        l.t("admin.schedule.title"),
        l.f("admin.schedule.lead", &[("tz", &tz().name())]),
        l.t("admin.schedule.col_job"),
        l.t("admin.schedule.col_plan"),
        l.t("admin.schedule.col_next"),
        l.t("admin.schedule.col_last"),
        l.t("admin.schedule.edit"),
    )
}
