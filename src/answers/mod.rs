// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Instant answers, shown above the results: calculations, unit conversions,
//! time in cities. Everything is computed locally, with no external services.
//! The texts (unit and city names, dates, numbers) follow the interface
//! language; the calculations are the same in every language.

mod calc;
mod clock;
mod units;

use crate::i18n::L;
use serde::Serialize;

#[derive(Serialize, Clone, Debug)]
pub struct Answer {
    /// Answer type: "calcolo" (calculation), "conversione" (conversion), "ora" (time).
    pub kind: &'static str,
    /// Small line above the result (the question, rephrased).
    pub question: String,
    /// The result, in large type.
    pub result: String,
    /// Line below the result.
    pub detail: String,
}

/// Number in Italian format: thousands separator and decimal comma, at most `sig` significant digits.
pub fn fmt_sig(v: f64, sig: i32) -> String {
    let rounded = if v == 0.0 { 0.0 } else {
        let p = 10f64.powi(sig - 1 - v.abs().log10().floor() as i32);
        (v * p).round() / p
    };
    let v = rounded;
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return crate::web::fmt_signed(v as i64);
    }
    let digits = (sig - v.abs().log10().floor() as i32 - 1).clamp(0, 12) as usize;
    let s = format!("{v:.digits$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let int: i64 = int.parse().unwrap_or(0);
    let neg = v < 0.0 && int == 0;
    let int = crate::web::fmt_signed(int);
    let int = if neg { format!("-{int}") } else { int };
    if frac.is_empty() { int } else { format!("{int},{frac}") }
}

/// Like `fmt_sig`, with the separators of the language.
pub fn fmt_sig_l(v: f64, sig: i32, l: L) -> String {
    fmt_sig(v, sig).replace('.', "\u{1}").replace(',', l.t("num.decimal")).replace('\u{1}', l.t("num.thousands"))
}

/// Name of a unit in the language (units.<name>, spaces as _); symbols stay as they are.
fn unit(name: &str, l: L) -> String {
    l.try_t(&format!("units.{}", name.replace(' ', "_"))).unwrap_or(name).to_string()
}

/// The instant answer to the query, in Italian (for the API and the search cache).
pub fn answer(q: &str) -> Option<Answer> {
    answer_in(q, L::get(crate::i18n::BASE))
}

/// The instant answer to the query, with texts in the given language.
pub fn answer_in(q: &str, l: L) -> Option<Answer> {
    if let Some(c) = units::convert(q) {
        return Some(Answer {
            kind: "conversione",
            question: format!("{} {} =", fmt_sig_l(c.value, 10, l), unit(c.from, l)),
            result: format!("{} {}", fmt_sig_l(c.result, 6, l), unit(c.to, l)),
            detail: String::new(),
        });
    }
    if let Some(t) = clock::city_time(q) {
        let city = l.try_t(&format!("city.{}", t.key)).unwrap_or(t.city);
        let weekday = l.t("answers.weekdays").split(',').nth(t.weekday).unwrap_or("");
        let month = l.t("date.months_long").split(',').nth(t.month0).unwrap_or("");
        let date = l.f("answers.date", &[("weekday", &weekday), ("day", &t.day), ("month", &month), ("year", &t.year)]);
        return Some(Answer {
            kind: "ora",
            question: l.f("answers.time_in", &[("city", &city)]),
            result: t.time,
            detail: format!("{date} · {}", t.zone),
        });
    }
    if let Some((expr, v)) = calc::evaluate(q) {
        return Some(Answer { kind: "calcolo", question: format!("{expr} ="), result: fmt_sig_l(v, 10, l), detail: String::new() });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(fmt_sig(1234567.0, 10), "1.234.567");
        assert_eq!(fmt_sig(3.14159265358979, 10), "3,141592654");
        assert_eq!(fmt_sig(-0.5, 10), "-0,5");
        assert_eq!(fmt_sig(6.2137119, 10), "6,2137119");
        assert_eq!(fmt_sig(6.213711922, 6), "6,21371");
        assert_eq!(fmt_sig(37.7777777, 6), "37,7778");
        assert_eq!(fmt_sig_l(1234.5, 10, L::get("en")), "1,234.5");
    }

    #[test]
    fn choice() {
        assert_eq!(answer("2+2").unwrap().result, "4");
        assert_eq!(answer("10 km in miglia").unwrap().kind, "conversione");
        assert!(answer("storia di roma").is_none());
    }

    #[test]
    fn languages() {
        let it = answer("10 km in miglia").unwrap();
        assert_eq!((it.question.as_str(), it.result.as_str()), ("10 km =", "6,21371 miglia"));
        let en = answer_in("10 km in miglia", L::get("en")).unwrap();
        assert_eq!(en.result, "6.21371 miles");
        assert_eq!(answer_in("ora a Roma", L::get("en")).unwrap().question, "Time in Rome");
        assert_eq!(answer("ora a Roma").unwrap().question, "Ora a Roma");
    }
}
