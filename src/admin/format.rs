// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Numbers, sizes, dates and durations in the administration's language.

use crate::i18n::L;

/// Integer with the language's thousands separator.
pub fn int(n: u64, l: L) -> String {
    crate::web::fmt_int_l(n, l)
}

/// Number with `digits` decimals and the language's decimal comma (or point).
pub fn dec(v: f64, digits: usize, l: L) -> String {
    format!("{v:.digits$}").replace('.', l.t("num.decimal"))
}

/// Weight or factor without useless zeros: 2, 0,5, 1,25.
pub fn factor(w: f64, l: L) -> String {
    let s = format!("{w:.2}");
    s.trim_end_matches('0').trim_end_matches('.').replace('.', l.t("num.decimal"))
}

pub fn bytes(n: u64, l: L) -> String {
    let units: Vec<&str> = l.t("admin.fmt.bytes").split(',').collect();
    let unit = |i: usize| units.get(i).copied().unwrap_or(["B", "KB", "MB", "GB"][i]);
    let (v, u) = match n {
        n if n >= 1 << 30 => (n as f64 / (1u64 << 30) as f64, unit(3)),
        n if n >= 1 << 20 => (n as f64 / (1u64 << 20) as f64, unit(2)),
        n if n >= 1 << 10 => (n as f64 / 1024.0, unit(1)),
        n => (n as f64, unit(0)),
    };
    format!("{} {u}", dec(v, 1, l))
}

/// Date only, in the language's format (6 dic 2026, Dec 6, 2026…).
pub fn date(ts: i64, l: L) -> String {
    use chrono::Datelike;
    let Some(d) = chrono::DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&chrono::Local)) else {
        return "—".into();
    };
    let month = l.t("date.months").split(',').nth(d.month0() as usize).unwrap_or("").trim();
    l.f("admin.fmt.date", &[("d", &d.day()), ("m", &month), ("y", &d.year())])
}

/// Short date and time: "5 dic 2026, 17:40" (the order comes from the catalog).
pub fn time(ts: i64, l: L) -> String {
    use chrono::{Datelike, Timelike};
    let Some(d) = chrono::DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&chrono::Local)) else {
        return "—".into();
    };
    let month = l.t("date.months").split(',').nth(d.month0() as usize).unwrap_or("").trim();
    l.f(
        "admin.fmt.datetime",
        &[
            ("d", &d.day()),
            ("m", &month),
            ("y", &d.year()),
            ("hh", &format!("{:02}", d.hour())),
            ("mm", &format!("{:02}", d.minute())),
        ],
    )
}

pub fn duration(secs: i64) -> String {
    match secs {
        s if s < 60 => format!("{s} s"),
        s if s < 3600 => format!("{} min {} s", s / 60, s % 60),
        s => format!("{} h {} min", s / 3600, (s % 3600) / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        let it = L::get("it");
        let en = L::get("en");
        assert_eq!(bytes(1536, it), "1,5 KB");
        assert_eq!(bytes(83 * 1024 * 1024, it), "83,0 MB");
        assert_eq!(bytes(1536, en), "1.5 KB");
        assert_eq!(bytes(1536, L::get("fr")), "1,5 Ko");
        assert_eq!(duration(316), "5 min 16 s");
        assert_eq!(factor(0.5, it), "0,5");
        assert_eq!(factor(2.0, en), "2");
        assert_eq!(int(12345, en), "12,345");
        let ts = chrono::NaiveDate::from_ymd_opt(2026, 12, 5).unwrap().and_hms_opt(17, 40, 0).unwrap();
        let ts = ts.and_local_timezone(chrono::Local).unwrap().timestamp();
        assert_eq!(time(ts, it), "5 dic 2026, 17:40");
        assert_eq!(time(ts, en), "Dec 5, 2026, 17:40");
    }
}
