// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Publication dates: ISO 8601, RFC 3339, RFC 2822, JSON-LD.

/// Reads a date in ISO 8601 / RFC 3339 or RFC 2822 format; discards dates
/// impossible for a publication (before 1995 or in the future).
pub fn parse_date(s: &str) -> Option<i64> {
    let ts = parse_date_any(s)?;
    (ts < chrono::Utc::now().timestamp() + 86_400).then_some(ts)
}

/// Like `parse_date`, but also accepts future dates (events).
pub fn parse_date_any(s: &str) -> Option<i64> {
    use chrono::{DateTime, NaiveDate, NaiveDateTime};
    let s = s.trim();
    if s.len() < 8 {
        return None;
    }
    let ts = DateTime::parse_from_rfc3339(s)
        .map(|d| d.timestamp())
        .or_else(|_| DateTime::parse_from_rfc2822(s).map(|d| d.timestamp()))
        .or_else(|_| DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%z").map(|d| d.timestamp()))
        .or_else(|_| DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f%z").map(|d| d.timestamp()))
        .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").map(|d| d.and_utc().timestamp()))
        .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").map(|d| d.and_utc().timestamp()))
        .or_else(|_| {
            NaiveDate::parse_from_str(s.get(..10).unwrap_or(s), "%Y-%m-%d")
                .map(|d| d.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp())
        })
        .ok()?;
    (ts > 788_918_400).then_some(ts)
}

/// Looks for `"key": "value"` in a JSON-LD block without parsing all of it
/// (many sites publish invalid JSON-LD).
pub(crate) fn json_date(txt: &str, key: &str) -> Option<i64> {
    let i = txt.find(key)?;
    let rest = &txt[i + key.len()..];
    let rest = rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let end = rest.find('"')?;
    parse_date(&rest[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;
    use url::Url;

    #[test]
    fn dates() {
        assert_eq!(parse_date("2024-03-05T10:00:00Z"), Some(1709632800));
        assert_eq!(parse_date("2024-03-05T11:00:00+01:00"), Some(1709632800));
        assert_eq!(parse_date("2024-03-05"), Some(1709596800));
        assert_eq!(parse_date("Tue, 05 Mar 2024 10:00:00 GMT"), Some(1709632800));
        assert_eq!(parse_date("1970-01-01"), None);
        let html = r#"<html><head><script type="application/ld+json">{"@type":"NewsArticle","datePublished": "2024-03-05T10:00:00Z"}</script></head><body><p>testo</p></body></html>"#;
        let p = parse(html, &Url::parse("https://a.it/").unwrap());
        assert_eq!(p.published, Some(1709632800));
    }
}
