// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Le pagine più recenti per prime: data di un indirizzo (dal percorso, come
//! /2024/05/31/ o /2024-05-31-titolo) o dalla sitemap (lastmod), per ordinare
//! la coda di un sito e scartare le pagine troppo vecchie (crawl.max_age_days).

use chrono::NaiveDate;
use url::Url;

fn ymd(y: &str, m: &str, d: &str) -> Option<i64> {
    let (y, m, d) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    if !(1995..=2100).contains(&y) {
        return None;
    }
    Some(NaiveDate::from_ymd_opt(y, m, d)?.and_hms_opt(0, 0, 0)?.and_utc().timestamp())
}

/// Data scritta nel percorso dell'indirizzo, se c'è (secondi Unix).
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
    // 2024-05-31 o 20240531 all'inizio di un pezzo del percorso.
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

/// Data ISO di una sitemap (2024-05-31 o 2024-05-31T10:00:00+02:00).
pub(crate) fn lastmod(s: &str) -> Option<i64> {
    let s = s.trim();
    chrono::DateTime::parse_from_rfc3339(s).map(|d| d.timestamp()).ok().or_else(|| (s.len() >= 10).then(|| ymd(&s[0..4], &s[5..7], &s[8..10])).flatten())
}

/// Vero se la data è più vecchia di crawl.max_age_days (0 = nessun limite).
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
    fn date_negli_indirizzi() {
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
