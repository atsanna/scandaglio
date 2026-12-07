// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Job scheduling ([schedule]): every half minute it checks whether a job is
//! due today (chosen day, time passed, not yet started today) and starts it if
//! its lane is free. The last start day of each job is kept in
//! data/pianificazione.json, so a restart does not repeat it.

use super::jobs::{Jobs, Lane, Then};
use super::{AdminState, Context};
use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use std::collections::HashMap;
use std::path::PathBuf;

pub const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const FILE: &str = "pianificazione.json";

/// A schedulable job: key in [schedule], lane, name, arguments, follow-up.
pub struct Planned {
    pub key: &'static str,
    lane: Lane,
    pub label: &'static str,
    args: &'static [&'static str],
    then: Then,
}

pub const PLANNED: [Planned; 8] = [
    Planned { key: "crawl", lane: Lane::Main, label: "crawl", args: &["crawl"], then: Then::IndexAdd },
    Planned { key: "refresh", lane: Lane::Main, label: "refresh", args: &["refresh"], then: Then::IndexAdd },
    Planned { key: "vectors", lane: Lane::Background, label: "vectors", args: &["vectors"], then: Then::Nothing },
    Planned { key: "images", lane: Lane::Background, label: "images", args: &["images"], then: Then::Nothing },
    Planned { key: "quality", lane: Lane::Background, label: "quality", args: &["quality"], then: Then::Nothing },
    Planned { key: "maps", lane: Lane::Background, label: "maps", args: &["maps", "--redownload"], then: Then::Nothing },
    Planned { key: "lists", lane: Lane::Main, label: "lists", args: &["lists"], then: Then::Nothing },
    Planned { key: "backup", lane: Lane::Background, label: "backup", args: &["backup"], then: Then::Nothing },
];

/// Time and days of a job from the configuration; None if it is not scheduled.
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

/// Last day (YYYY-MM-DD, in the chosen time zone) on which each job started.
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

/// Time just saved: if it has already passed today, it applies from tomorrow
/// (otherwise the "same day" catch-up would start the job immediately).
pub fn skip_today_if_passed(ctx: &Context, key: &str) {
    let Some((t, _)) = when(key) else { return };
    let local = Utc::now().with_timezone(&tz());
    if local.time() >= t {
        mark(ctx, &format!("{key}{SKIP}"), local.date_naive());
    }
}

/// Suffix of the "skipped today" entry in pianificazione.json (not a start).
const SKIP: &str = ":saltato";

/// The day to consider "already done" for a job: the last start or the skipped
/// day, whichever is more recent (YYYY-MM-DD dates compare as text).
pub fn done_day<'a>(last: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    let run = last.get(key).map(String::as_str);
    let skip = last.get(&format!("{key}{SKIP}")).map(String::as_str);
    run.max(skip)
}

/// Next start: "due" if it is today and has not started yet.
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

/// Starts the due jobs whose lane is free.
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
        // Content-based images turned off: the scheduled job does not start (it would fail at once).
        if p.key == "images" && !crate::config::current().images.enabled {
            continue;
        }
        if !start(&mut jobs, ctx, p) {
            continue;
        }
        mark(ctx, p.key, now.with_timezone(&tz()).date_naive());
        tracing::info!("schedule: started {}", p.key);
    }
}

fn start(jobs: &mut Jobs, ctx: &Context, p: &Planned) -> bool {
    // A crawl or index started by hand holds the archive: wait.
    let writer_busy = p.lane == Lane::Main && crate::lock::Lock::holder(&ctx.data, crate::lock::WRITER).is_some();
    if jobs.busy(p.lane) || writer_busy {
        return false;
    }
    let args: Vec<String> = p.args.iter().map(|s| s.to_string()).collect();
    match jobs.spawn(ctx, p.lane, p.label, &args, p.then) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!("schedule: {} not started: {e:#}", p.key);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(); // Monday
        assert!(day_ok(&[], d));
        assert!(day_ok(&["mon".into()], d));
        assert!(!day_ok(&["sun".into(), "sat".into()], d));
    }
}
