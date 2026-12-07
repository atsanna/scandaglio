// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Calculator: expressions with + − × ÷ ^ %, parentheses, functions and constants.
//! "2+2", "3,5 * 2", "sqrt(16) + 2^3", "15% di 80", "sin(pi/2)".

/// Evaluates the expression if the query really is a calculation.
pub fn evaluate(q: &str) -> Option<(String, f64)> {
    let q = q.trim().trim_end_matches(['=', '?']).trim();
    if q.is_empty() || q.len() > 200 {
        return None;
    }
    if let Some(v) = percent_of(q) {
        return Some((q.to_string(), v));
    }
    let expr = normalize(q)?;
    // A number on its own (2024) or a word is not a calculation.
    if !expr.chars().any(|c| "+-*/^%(".contains(c)) {
        return None;
    }
    let mut p = Parser { s: expr.as_bytes(), i: 0 };
    let v = p.expr()?;
    p.ws();
    (p.i == p.s.len() && v.is_finite()).then(|| (q.to_string(), v))
}

/// "15% di 80", "15% of 80".
fn percent_of(q: &str) -> Option<f64> {
    let (a, b) = q.split_once(" di ").or_else(|| q.split_once(" of "))?;
    let pct: f64 = a.trim().strip_suffix('%')?.trim().replace(',', ".").parse().ok()?;
    let base: f64 = b.trim().replace(',', ".").parse().ok()?;
    Some(pct / 100.0 * base)
}

/// Typographic symbols and decimal comma → ASCII form; `None` if there are unrelated words.
fn normalize(q: &str) -> Option<String> {
    let mut s = q.to_lowercase().replace(['×', '·'], "*").replace(['÷', ':'], "/").replace('−', "-").replace('π', "pi");
    if !s.contains('.') {
        s = s.replace(',', ".");
    }
    // "3x4" as multiplication, only between digits.
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let between_digits = i > 0 && i + 1 < chars.len() && chars[i - 1].is_ascii_digit() && chars[i + 1].is_ascii_digit();
        out.push(if c == 'x' && between_digits { '*' } else { c });
    }
    let words = out.split(|c: char| !c.is_ascii_alphabetic()).filter(|w| !w.is_empty());
    for w in words {
        if !FUNCS.contains(&w) && w != "pi" && w != "e" {
            return None;
        }
    }
    Some(out)
}

const FUNCS: &[&str] = &[
    "sqrt", "cbrt", "sin", "cos", "tan", "asin", "acos", "atan", "ln", "log", "exp", "abs", "round", "floor", "ceil",
];

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i] == b' ' {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.i < self.s.len() && self.s[self.i] == c {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn expr(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        loop {
            if self.eat(b'+') {
                v += self.term()?;
            } else if self.eat(b'-') {
                v -= self.term()?;
            } else {
                return Some(v);
            }
        }
    }

    fn term(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        loop {
            if self.eat(b'*') {
                v *= self.power()?;
            } else if self.eat(b'/') {
                v /= self.power()?;
            } else if self.eat(b'%') {
                // "200 * 15%" → percentage; "7 % 3" → remainder.
                self.ws();
                if self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || self.s[self.i] == b'(') {
                    v %= self.power()?;
                } else {
                    v /= 100.0;
                }
            } else {
                return Some(v);
            }
        }
    }

    fn power(&mut self) -> Option<f64> {
        let base = self.unary()?;
        if self.eat(b'^') {
            return Some(base.powf(self.power()?));
        }
        Some(base)
    }

    fn unary(&mut self) -> Option<f64> {
        if self.eat(b'-') {
            return Some(-self.unary()?);
        }
        if self.eat(b'+') {
            return self.unary();
        }
        self.atom()
    }

    fn atom(&mut self) -> Option<f64> {
        self.ws();
        if self.eat(b'(') {
            let v = self.expr()?;
            return self.eat(b')').then_some(v);
        }
        let start = self.i;
        while self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || self.s[self.i] == b'.') {
            self.i += 1;
        }
        if self.i > start {
            return std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok();
        }
        while self.i < self.s.len() && self.s[self.i].is_ascii_alphabetic() {
            self.i += 1;
        }
        let name = std::str::from_utf8(&self.s[start..self.i]).ok()?;
        match name {
            "pi" => Some(std::f64::consts::PI),
            "e" => Some(std::f64::consts::E),
            f if FUNCS.contains(&f) => {
                let x = self.atom()?;
                Some(match f {
                    "sqrt" => x.sqrt(),
                    "cbrt" => x.cbrt(),
                    "sin" => x.sin(),
                    "cos" => x.cos(),
                    "tan" => x.tan(),
                    "asin" => x.asin(),
                    "acos" => x.acos(),
                    "atan" => x.atan(),
                    "ln" => x.ln(),
                    "log" => x.log10(),
                    "exp" => x.exp(),
                    "abs" => x.abs(),
                    "round" => x.round(),
                    "floor" => x.floor(),
                    _ => x.ceil(),
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(q: &str) -> Option<f64> {
        evaluate(q).map(|(_, v)| v)
    }

    #[test]
    fn calculations() {
        assert_eq!(v("2+2"), Some(4.0));
        assert_eq!(v("3,5 * 2"), Some(7.0));
        assert_eq!(v("2^3^2"), Some(512.0));
        assert_eq!(v("(1 + 2) × 3"), Some(9.0));
        assert_eq!(v("sqrt(16) + 1"), Some(5.0));
        assert_eq!(v("15% di 80"), Some(12.0));
        assert_eq!(v("200 * 15%"), Some(30.0));
        assert_eq!(v("7 % 3"), Some(1.0));
        assert_eq!(v("3x4"), Some(12.0));
        assert!((v("sin(pi/2)").unwrap() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn non_calculations() {
        assert_eq!(v("2024"), None);
        assert_eq!(v("covid-19"), None);
        assert_eq!(v("roma - milano"), None);
        assert_eq!(v("1/0"), None);
    }
}
