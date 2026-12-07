// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Helper functions for the pages: escaping, numbers and dates in the interface
//! language, language names, labels.

use crate::i18n::L;
use crate::search::Engine;

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

pub(crate) fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Integer with the language's thousands separator.
pub(crate) fn fmt_int_l(n: u64, l: L) -> String {
    fmt_int(n).replace('.', l.t("num.thousands"))
}

pub(crate) fn fmt_int(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Signed integer with thousands separator: -1234567 → "-1.234.567".
pub(crate) fn fmt_signed(n: i64) -> String {
    if n < 0 { format!("-{}", fmt_int(n.unsigned_abs())) } else { fmt_int(n as u64) }
}

/// Decimal number with the language's decimal comma or point: 4.6 → "4,6" in Italian.
pub(crate) fn fmt_dec(v: f64, decimals: usize, l: L) -> String {
    format!("{v:.decimals$}").replace('.', l.t("num.decimal"))
}

/// Abbreviated month in the language (date.months of the common catalog), from 0 to 11.
pub(crate) fn month_short(m0: usize, l: L) -> &'static str {
    l.t("date.months").split(',').nth(m0).unwrap_or("")
}

/// "3 hours ago" for recent dates, otherwise "Mar 5, 2024", in the language.
pub(crate) fn fmt_date(ts: i64, l: L) -> String {
    let now = chrono::Utc::now().timestamp();
    let ago = now - ts;
    if (0..3600).contains(&ago) {
        return l.n("when.minutes", (ago / 60).max(1) as u64);
    }
    if (0..86_400).contains(&ago) {
        return l.n("when.hours", (ago / 3600) as u64);
    }
    if (0..7 * 86_400).contains(&ago) {
        return l.n("when.days", (ago / 86_400) as u64);
    }
    fmt_day(ts, l)
}

/// Always the calendar date, even if recent: "Mar 5, 2024".
pub(crate) fn fmt_day(ts: i64, l: L) -> String {
    use chrono::Datelike;
    match chrono::DateTime::from_timestamp(ts, 0) {
        Some(d) => l.f("when.date", &[("d", &d.day()), ("m", &month_short(d.month0() as usize, l)), ("y", &d.year())]),
        None => String::new(),
    }
}

/// Coloured monogram instead of the favicon (which would have to be requested from the site).
pub(crate) fn monogram(host: &str) -> String {
    let name = host.trim_start_matches("www.");
    let initial = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    let hue = crate::text::fnv64(name) % 360;
    format!(r#"<span class="mono" style="--h:{hue}" aria-hidden="true">{}</span>"#, esc(&initial))
}

pub(crate) fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Name of the results language in the interface language: "English".
pub(crate) fn lang_name_l(code: &str, l: L) -> String {
    l.try_t(&format!("langs.{code}")).map(String::from).unwrap_or_else(|| code.to_string())
}

/// "English (en)", or just the code if the language has no name.
pub(crate) fn lang_label(code: &str, l: L) -> String {
    let n = lang_name_l(code, l);
    if n == code { code.to_string() } else { format!("{} ({code})", capitalize(&n)) }
}

pub(crate) fn lang_options(e: &Engine, selected: Option<&str>, any_label: &str, l: L) -> String {
    let mut o = format!(r#"<option value="">{}</option>"#, esc(any_label));
    for (code, n) in e.stats().langs.iter().filter(|(c, n)| !c.is_empty() && *n >= 3).take(40) {
        o.push_str(&format!(
            r#"<option value="{}"{}>{} · {}</option>"#,
            esc(code),
            if Some(code.as_str()) == selected { " selected" } else { "" },
            esc(&lang_label(code, l)),
            esc(&l.n("count.pages", *n as u64))
        ));
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_languages() {
        let (it, en) = (L::get("it"), L::get("en"));
        assert_eq!(fmt_date(1_709_640_000, it), "5 mar 2024");
        assert_eq!(fmt_date(1_709_640_000, en), "Mar 5, 2024");
        assert_eq!(lang_label("en", it), "Inglese (en)");
        assert_eq!(lang_label("de", en), "German (de)");
        assert_eq!(fmt_dec(4.6, 1, it), "4,6");
    }
}
