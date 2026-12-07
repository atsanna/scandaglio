// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Pianificazione dei lavori ([schedule]): ogni mezzo minuto si controlla se un
//! lavoro è dovuto oggi (giorno scelto, ora passata, non ancora partito oggi) e
//! lo si avvia se la sua corsia è libera. L'ultimo giorno di avvio di ogni lavoro
//! sta in data/pianificazione.json, così un riavvio non lo ripete.

use super::jobs::{Jobs, Lane, Then};
use super::{AdminState, Context};
use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use std::collections::HashMap;
use std::path::PathBuf;

pub const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const FILE: &str = "pianificazione.json";

/// Un lavoro pianificabile: chiave in [schedule], corsia, nome, argomenti, seguito.
pub struct Planned {
    pub key: &'static str,
    lane: Lane,
    pub label: &'static str,
    args: &'static [&'static str],
    then: Then,
}

pub const PLANNED: [Planned; 8] = [
    Planned { key: "crawl", lane: Lane::Main, label: "crawl", args: &["crawl"], then: Then::IndexAdd },
    Planned { key: "refresh", lane: Lane::Main, label: "refresh", args: &["aggiorna"], then: Then::IndexAdd },
    Planned { key: "vectors", lane: Lane::Background, label: "vectors", args: &["vettori"], then: Then::Nothing },
    Planned { key: "images", lane: Lane::Background, label: "images", args: &["immagini"], then: Then::Nothing },
    Planned { key: "quality", lane: Lane::Background, label: "quality", args: &["qualita"], then: Then::Nothing },
    Planned { key: "maps", lane: Lane::Background, label: "maps", args: &["mappe", "--rifai"], then: Then::Nothing },
    Planned { key: "lists", lane: Lane::Main, label: "lists", args: &["liste"], then: Then::Nothing },
    Planned { key: "backup", lane: Lane::Background, label: "backup", args: &["backup"], then: Then::Nothing },
];

/// Ora e giorni di un lavoro dalla configurazione; None se non è pianificato.
pub fn when(key: &str) -> Option<(NaiveTime, Vec<String>)> {
    let s = crate::config::current().schedule.clone();
    let (at, days) = match key {
        "crawl" => (s.crawl_at, s.crawl_days),
        "refresh" => (s.refresh_at, s.refresh_days),
        "vectors" => (s.vectors_at, s.vectors_days),
        "images" => (s.images_at, s.images_days),
        "quality" => (s.quality_at, s.quality_days),
        "maps" => (s.maps_at, s.maps_days),
        "lists" => (s.lists_at, s.lists_days),
        "backup" => (s.backup_at, s.backup_days),
        _ => return None,
    };
    let t = NaiveTime::parse_from_str(at.trim(), "%H:%M").ok()?;
    Some((t, days.iter().map(|d| d.trim().to_lowercase()).collect()))
}

pub fn tz() -> Tz {
    crate::config::current().schedule.timezone.parse().unwrap_or(chrono_tz::Europe::Rome)
}

fn day_ok(days: &[String], d: NaiveDate) -> bool {
    days.is_empty() || days.iter().any(|x| x == DAYS[d.weekday().num_days_from_monday() as usize])
}

fn file(ctx: &Context) -> PathBuf {
    ctx.data.join(FILE)
}

/// Ultimo giorno (AAAA-MM-GG, nel fuso scelto) in cui ogni lavoro è partito.
pub fn last_runs(ctx: &Context) -> HashMap<String, String> {
    std::fs::read_to_string(file(ctx)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn mark(ctx: &Context, key: &str, day: NaiveDate) {
    let mut m = last_runs(ctx);
    m.insert(key.to_string(), day.to_string());
    if let Ok(s) = serde_json::to_string_pretty(&m) {
        let _ = std::fs::write(file(ctx), s);
    }
}

/// Orario appena salvato: se oggi è già passato, vale da domani (altrimenti il
/// recupero «nello stesso giorno» avvierebbe il lavoro subito).
pub fn skip_today_if_passed(ctx: &Context, key: &str) {
    let Some((t, _)) = when(key) else { return };
    let local = Utc::now().with_timezone(&tz());
    if local.time() >= t {
        mark(ctx, &format!("{key}{SKIP}"), local.date_naive());
    }
}

/// Suffisso della voce «oggi saltato» in pianificazione.json (non è un avvio).
const SKIP: &str = ":saltato";

/// Il giorno da considerare «già fatto» per un lavoro: l'ultimo avvio o il
/// giorno saltato, il più recente (le date AAAA-MM-GG si confrontano come testo).
pub fn done_day<'a>(last: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    let run = last.get(key).map(String::as_str);
    let skip = last.get(&format!("{key}{SKIP}")).map(String::as_str);
    run.max(skip)
}

/// Prossimo avvio: "dovuto" se tocca oggi e non è ancora partito.
pub enum Next {
    Due,
    At(DateTime<Tz>),
}

pub fn next(key: &str, now: DateTime<Utc>, last: Option<&str>) -> Option<Next> {
    let (t, days) = when(key)?;
    let tz = tz();
    let local = now.with_timezone(&tz);
    let today = local.date_naive();
    if day_ok(&days, today) && local.time() >= t && last != Some(today.to_string().as_str()) {
        return Some(Next::Due);
    }
    (0..8).map(|i| today + chrono::Days::new(i)).filter(|d| day_ok(&days, *d)).find_map(|d| {
        let at = tz.from_local_datetime(&d.and_time(t)).earliest()?;
        (at > local).then_some(Next::At(at))
    })
}

/// Avvia i lavori dovuti che trovano la corsia libera.
pub fn tick(state: &AdminState) {
    let ctx = &state.ctx;
    let last = last_runs(ctx);
    let now = Utc::now();
    let mut jobs = state.jobs.lock().unwrap();
    jobs.poll(ctx);
    for p in &PLANNED {
        if !matches!(next(p.key, now, done_day(&last, p.key)), Some(Next::Due)) {
            continue;
        }
        // Le immagini per contenuto spente: il lavoro pianificato non parte (fallirebbe subito).
        if p.key == "images" && !crate::config::current().images.enabled {
            continue;
        }
        if !start(&mut jobs, ctx, p) {
            continue;
        }
        mark(ctx, p.key, now.with_timezone(&tz()).date_naive());
        tracing::info!("pianificazione: avviato {}", p.key);
    }
}

fn start(jobs: &mut Jobs, ctx: &Context, p: &Planned) -> bool {
    // Un crawl o un indice avviati a mano tengono l'archivio: si aspetta.
    let writer_busy = p.lane == Lane::Main && crate::lock::Lock::holder(&ctx.data, crate::lock::WRITER).is_some();
    if jobs.busy(p.lane) || writer_busy {
        return false;
    }
    let args: Vec<String> = p.args.iter().map(|s| s.to_string()).collect();
    match jobs.spawn(ctx, p.lane, p.label, &args, p.then) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!("pianificazione: {} non avviato: {e:#}", p.key);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn giorni() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(); // lunedì
        assert!(day_ok(&[], d));
        assert!(day_ok(&["mon".into()], d));
        assert!(!day_ok(&["sun".into(), "sat".into()], d));
    }
}
