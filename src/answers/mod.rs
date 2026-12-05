//! Risposte immediate, mostrate sopra i risultati: calcoli, conversioni di
//! unità, ora nelle città. Tutto calcolato in locale, senza servizi esterni.

mod calc;
mod clock;
mod units;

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

/// Numero in italiano: separatore delle migliaia e virgola decimale, al più 10 cifre significative.
pub fn fmt_number(v: f64) -> String {
    fmt_sig(v, 10)
}

/// Come `fmt_number`, con al più `sig` cifre significative.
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

/// La risposta immediata alla query, se ce n'è una.
pub fn answer(q: &str) -> Option<Answer> {
    if let Some(c) = units::convert(q) {
        return Some(Answer {
            kind: "conversione",
            question: format!("{} {} =", fmt_number(c.value), c.from),
            result: format!("{} {}", fmt_sig(c.result, 6), c.to),
            detail: String::new(),
        });
    }
    if let Some(t) = clock::city_time(q) {
        return Some(Answer {
            kind: "ora",
            question: format!("Ora a {}", t.city),
            result: t.time,
            detail: format!("{} · {}", t.date, t.zone),
        });
    }
    if let Some((expr, v)) = calc::evaluate(q) {
        return Some(Answer { kind: "calcolo", question: format!("{expr} ="), result: fmt_number(v), detail: String::new() });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeri() {
        assert_eq!(fmt_number(1234567.0), "1.234.567");
        assert_eq!(fmt_number(3.14159265358979), "3,141592654");
        assert_eq!(fmt_number(-0.5), "-0,5");
        assert_eq!(fmt_number(6.2137119), "6,2137119");
        assert_eq!(fmt_sig(6.213711922, 6), "6,21371");
        assert_eq!(fmt_sig(37.7777777, 6), "37,7778");
    }

    #[test]
    fn scelta() {
        assert_eq!(answer("2+2").unwrap().result, "4");
        assert_eq!(answer("10 km in miglia").unwrap().kind, "conversione");
        assert!(answer("storia di roma").is_none());
    }
}
