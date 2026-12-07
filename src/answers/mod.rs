// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Risposte immediate, mostrate sopra i risultati: calcoli, conversioni di
//! unità, ora nelle città. Tutto calcolato in locale, senza servizi esterni.
//! I testi (nomi delle unità e delle città, date, numeri) seguono la lingua
//! dell'interfaccia; i calcoli sono gli stessi in ogni lingua.

mod calc;
mod clock;
mod units;

use crate::i18n::L;
use serde::Serialize;

#[derive(Serialize, Clone, Debug)]
pub struct Answer {
    /// Tipo di risposta: "calcolo", "conversione", "ora".
    pub kind: &'static str,
    /// Riga piccola sopra il risultato (la domanda, riformulata).
    pub question: String,
    /// Il risultato, grande.
    pub result: String,
    /// Riga sotto il risultato.
    pub detail: String,
}

/// Numero in italiano: separatore delle migliaia e virgola decimale, al più `sig` cifre significative.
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

/// Come `fmt_sig`, con i separatori della lingua.
pub fn fmt_sig_l(v: f64, sig: i32, l: L) -> String {
    fmt_sig(v, sig).replace('.', "\u{1}").replace(',', l.t("num.decimal")).replace('\u{1}', l.t("num.thousands"))
}

/// Nome di un'unità nella lingua (units.<nome>, spazi come _); i simboli restano.
fn unit(name: &str, l: L) -> String {
    l.try_t(&format!("units.{}", name.replace(' ', "_"))).unwrap_or(name).to_string()
}

/// La risposta immediata alla query, in italiano (per l'API e la cache delle ricerche).
pub fn answer(q: &str) -> Option<Answer> {
    answer_in(q, L::get(crate::i18n::BASE))
}

/// La risposta immediata alla query, con i testi nella lingua indicata.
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
    fn numeri() {
        assert_eq!(fmt_sig(1234567.0, 10), "1.234.567");
        assert_eq!(fmt_sig(3.14159265358979, 10), "3,141592654");
        assert_eq!(fmt_sig(-0.5, 10), "-0,5");
        assert_eq!(fmt_sig(6.2137119, 10), "6,2137119");
        assert_eq!(fmt_sig(6.213711922, 6), "6,21371");
        assert_eq!(fmt_sig(37.7777777, 6), "37,7778");
        assert_eq!(fmt_sig_l(1234.5, 10, L::get("en")), "1,234.5");
    }

    #[test]
    fn scelta() {
        assert_eq!(answer("2+2").unwrap().result, "4");
        assert_eq!(answer("10 km in miglia").unwrap().kind, "conversione");
        assert!(answer("storia di roma").is_none());
    }

    #[test]
    fn lingue() {
        let it = answer("10 km in miglia").unwrap();
        assert_eq!((it.question.as_str(), it.result.as_str()), ("10 km =", "6,21371 miglia"));
        let en = answer_in("10 km in miglia", L::get("en")).unwrap();
        assert_eq!(en.result, "6.21371 miles");
        assert_eq!(answer_in("ora a Roma", L::get("en")).unwrap().question, "Time in Rome");
        assert_eq!(answer("ora a Roma").unwrap().question, "Ora a Roma");
    }
}
