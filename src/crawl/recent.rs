// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Newest pages first: the date of an address (from the path, such as
//! /2024/05/31/ or /2024-05-31-title) or from the sitemap (lastmod), to sort
//! a site's queue and discard pages that are too old (crawl.max_age_days).

use chrono::NaiveDate;
use url::Url;

fn ymd(y: &str, m: &str, d: &str) -> Option<i64> {
    let (y, m, d) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    if !(1995..=2100).contains(&y) {
        return None;
    }
    Some(NaiveDate::from_ymd_opt(y, m, d)?.and_hms_opt(0, 0, 0)?.and_utc().timestamp())
}

/// Date written in the address path, if any (Unix seconds).
pub(crate) fn url_date(u: &Url) -> Option<i64> {
    let segs: Vec<&str> = u.path_segments()?.filter(|s| !s.is_empty()).collect();
    for w in segs.windows(3) {
        if w[0].len() == 4 && w[1].len() <= 2 && w[2].len() <= 2 {
            if let Some(t) = ymd(w[0], w[1], w[2]) {
                return Some(t);
            }
        }
    }
    for w in segs.windows(2) {
        if w[0].len() == 4 && w[1].len() <= 2 {
            if let Some(t) = ymd(w[0], w[1], "1") {
                return Some(t);
            }
        }
    }
    // 2024-05-31 or 20240531 at the start of a path segment.
    for s in &segs {
        let b = s.as_bytes();
        if b.len() >= 10 && b[4] == b'-' && b[7] == b'-' {
            if let Some(t) = ymd(&s[0..4], &s[5..7], &s[8..10]) {
                return Some(t);
            }
        }
        if b.len() >= 8 && b[..8].iter().all(u8::is_ascii_digit) {
            if let Some(t) = ymd(&s[0..4], &s[4..6], &s[6..8]) {
                return Some(t);
            }
        }
    }
    None
}

/// ISO date from a sitemap (2024-05-31 or 2024-05-31T10:00:00+02:00).
pub(crate) fn lastmod(s: &str) -> Option<i64> {
    let s = s.trim();
    chrono::DateTime::parse_from_rfc3339(s).map(|d| d.timestamp()).ok().or_else(|| (s.len() >= 10).then(|| ymd(&s[0..4], &s[5..7], &s[8..10])).flatten())
}

/// True if the date is older than crawl.max_age_days (0 = no limit).
pub(crate) fn too_old(date: Option<i64>) -> bool {
    let days = crate::config::current().crawl.max_age_days;
    match date {
        Some(t) if days > 0 => t < chrono::Utc::now().timestamp() - days as i64 * 86_400,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_in_addresses() {
        let d = |s: &str| url_date(&Url::parse(s).unwrap());
        assert_eq!(d("https://a.it/sassari/cronaca/2014/07/30/news/x-1.968"), ymd("2014", "07", "30"));
        assert_eq!(d("https://a.it/blog/2024/05/titolo"), ymd("2024", "05", "1"));
        assert_eq!(d("https://a.it/2024-05-31-titolo"), ymd("2024", "05", "31"));
        assert_eq!(d("https://a.it/archivio/20240531/x"), ymd("2024", "05", "31"));
        assert_eq!(d("https://a.it/prodotti/12345/x"), None);
        assert_eq!(lastmod("2024-05-31T10:00:00+02:00"), Some(1717142400));
        assert_eq!(lastmod("2024-05-31"), ymd("2024", "05", "31"));
    }
}
