// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Interpretazione della query: parole, frasi, OR, esclusioni e operatori in stile Google.

/// Dove deve comparire una parola.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Scope {
    #[default]
    Any,
    Title,
    Url,
    Text,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub scope: Scope,
}

#[derive(Default, Debug)]
pub struct ParsedQuery {
    /// Gruppi in AND; dentro un gruppo le alternative sono in OR.
    pub groups: Vec<Vec<Word>>,
    pub phrases: Vec<(String, Scope)>,
    pub excluded: Vec<String>,
    pub site: Option<String>,
    pub lang: Option<String>,
    /// Inizio (incluso) e fine (esclusa) dell'intervallo di date, secondi Unix.
    pub after: Option<i64>,
    pub before: Option<i64>,
    /// Siti esclusi con -site:.
    pub exclude_sites: Vec<String>,
    /// Tipo di file (filetype: o ext:): html, pdf…
    pub filetype: Option<String>,
    /// define: — la risposta è una definizione.
    pub define: bool,
}

pub(crate) const OPERATORS: &[&str] = &[
    "site", "lang", "before", "after", "intitle", "inurl", "intext", "allintitle", "allinurl",
    "allintext", "filetype", "ext", "define",
];

/// Intervallo numerico "2020..2024" → i numeri, se non sono troppi.
fn number_range(t: &str) -> Option<Vec<String>> {
    let (a, b) = t.split_once("..")?;
    let (a, b): (i64, i64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (b >= a && b - a <= 60).then(|| (a..=b).map(|n| n.to_string()).collect())
}

/// "esempio.it", "https://esempio.it/x" → "esempio.it".
fn site_of(v: &str) -> Option<String> {
    let r = v.split("://").last().unwrap_or(v);
    let r = r.split('/').next().unwrap_or(r).to_lowercase();
    (!r.is_empty()).then_some(r)
}

/// "2024", "2024-03", "2024-03-05" (anche con /) → inizio del periodo.
pub fn parse_day(s: &str) -> Option<i64> {
    let s = s.replace('/', "-");
    let mut it = s.split('-');
    let y: i32 = it.next()?.parse().ok()?;
    let m: u32 = it.next().map(|x| x.parse().ok()).unwrap_or(Some(1))?;
    let d: u32 = it.next().map(|x| x.parse().ok()).unwrap_or(Some(1))?;
    chrono::NaiveDate::from_ymd_opt(y, m, d).map(|d| d.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp())
}

impl ParsedQuery {
    pub fn parse(q: &str) -> Self {
        let mut parts: Vec<(String, bool)> = Vec::new();
        let mut cur = String::new();
        let mut in_quote = false;
        let flush_words = |cur: &str, parts: &mut Vec<(String, bool)>| {
            for w in cur.split_whitespace() {
                parts.push((w.to_string(), false));
            }
        };
        for c in q.chars() {
            if c == '"' || c == '“' || c == '”' {
                if in_quote {
                    if !cur.trim().is_empty() {
                        parts.push((cur.trim().to_string(), true));
                    }
                } else {
                    flush_words(&cur, &mut parts);
                }
                cur.clear();
                in_quote = !in_quote;
            } else {
                cur.push(c);
            }
        }
        if in_quote && !cur.trim().is_empty() {
            parts.push((cur.trim().to_string(), true));
        } else {
            flush_words(&cur, &mut parts);
        }

        let mut pq = ParsedQuery::default();
        let mut all_scope = Scope::Any;
        let mut pending_scope: Option<Scope> = None;
        let mut join_next = false;
        let push_word = |pq: &mut ParsedQuery, w: Word, join_next: &mut bool| {
            match pq.groups.last_mut() {
                Some(last) if *join_next => last.push(w),
                _ => pq.groups.push(vec![w]),
            }
            *join_next = false;
        };
        for (t, quoted) in parts {
            if quoted {
                let scope = pending_scope.take().unwrap_or(all_scope);
                pq.phrases.push((t, scope));
                join_next = false;
                continue;
            }
            if t == "OR" || t == "|" {
                join_next = !pq.groups.is_empty();
                continue;
            }
            let lower = t.to_lowercase();
            let (op, val) = match lower.split_once(':') {
                Some((o, _)) if OPERATORS.contains(&o) => (o.to_string(), t[o.len() + 1..].to_string()),
                _ => (String::new(), t.clone()),
            };
            let scope_of = |o: &str| match o.trim_start_matches("all") {
                "intitle" => Scope::Title,
                "inurl" => Scope::Url,
                _ => Scope::Text,
            };
            match op.as_str() {
                "site" => pq.site = site_of(&val).or(pq.site.take()),
                "filetype" | "ext" if !val.is_empty() => pq.filetype = Some(val.trim_start_matches('.').to_lowercase()),
                "define" => {
                    pq.define = true;
                    if !val.is_empty() {
                        push_word(&mut pq, Word { text: val, scope: all_scope }, &mut join_next);
                    }
                }
                "lang" if !val.is_empty() => pq.lang = Some(val.to_lowercase()),
                "after" => pq.after = parse_day(&val),
                "before" => pq.before = parse_day(&val),
                "intitle" | "inurl" | "intext" => {
                    if val.is_empty() {
                        pending_scope = Some(scope_of(&op));
                    } else {
                        push_word(&mut pq, Word { text: val, scope: scope_of(&op) }, &mut join_next);
                    }
                }
                "allintitle" | "allinurl" | "allintext" => {
                    all_scope = scope_of(&op);
                    if !val.is_empty() {
                        push_word(&mut pq, Word { text: val, scope: all_scope }, &mut join_next);
                    }
                }
                _ => {
                    if let Some(site) = lower.strip_prefix("-site:").and_then(site_of) {
                        pq.exclude_sites.push(site);
                    } else if let Some(nums) = number_range(&t) {
                        let alts: Vec<Word> = nums.into_iter().map(|n| Word { text: n, scope: all_scope }).collect();
                        pq.groups.push(alts);
                        join_next = false;
                    } else if t.chars().count() > 1 && t.starts_with('-') {
                        pq.excluded.push(t[1..].to_string());
                    } else {
                        push_word(&mut pq, Word { text: t, scope: all_scope }, &mut join_next);
                    }
                }
            }
        }
        pq
    }

    /// Solo parole, senza operatori, frasi, filtri o esclusioni.
    pub fn is_plain(&self) -> bool {
        self.phrases.is_empty() && self.excluded.is_empty() && self.site.is_none() && self.lang.is_none()
            && self.after.is_none() && self.before.is_none() && self.exclude_sites.is_empty() && self.filetype.is_none()
            && self.groups.iter().all(|g| g.len() == 1 && g[0].scope == Scope::Any)
    }

    /// Tutte le parole cercate, senza operatori.
    pub fn words(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.groups.iter().flatten().map(|w| w.text.as_str()).collect();
        for (p, _) in &self.phrases {
            v.extend(p.split_whitespace());
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(t: &str, scope: Scope) -> Word {
        Word { text: t.into(), scope }
    }

    #[test]
    fn interpreta_query() {
        let pq = ParsedQuery::parse(r#"gatto "divano rosso" -cane site:it.wikipedia.org lang:it"#);
        assert_eq!(pq.groups, vec![vec![w("gatto", Scope::Any)]]);
        assert_eq!(pq.phrases, vec![("divano rosso".to_string(), Scope::Any)]);
        assert_eq!(pq.excluded, vec!["cane"]);
        assert_eq!(pq.site.as_deref(), Some("it.wikipedia.org"));
        assert_eq!(pq.lang.as_deref(), Some("it"));
    }

    #[test]
    fn operatori_google() {
        let pq = ParsedQuery::parse(r#"roma OR milano intitle:storia inurl:wiki after:2020 before:2024-06"#);
        assert_eq!(pq.groups[0], vec![w("roma", Scope::Any), w("milano", Scope::Any)]);
        assert_eq!(pq.groups[1], vec![w("storia", Scope::Title)]);
        assert_eq!(pq.groups[2], vec![w("wiki", Scope::Url)]);
        assert_eq!(pq.after, parse_day("2020-01-01"));
        assert_eq!(pq.before, parse_day("2024-06-01"));
        let pq = ParsedQuery::parse(r#"allintitle: rust linguaggio intitle:"sistema solare""#);
        assert_eq!(pq.groups, vec![vec![w("rust", Scope::Title)], vec![w("linguaggio", Scope::Title)]]);
        assert_eq!(pq.phrases, vec![("sistema solare".to_string(), Scope::Title)]);
        assert_eq!(parse_day("2024-02-30"), None);
        let pq = ParsedQuery::parse("olimpiadi 2020..2024 -site:esempio.it filetype:PDF define:entropia");
        assert_eq!(pq.groups[1].len(), 5);
        assert_eq!(pq.exclude_sites, vec!["esempio.it"]);
        assert_eq!(pq.filetype.as_deref(), Some("pdf"));
        assert!(pq.define);
        assert_eq!(pq.groups[2], vec![w("entropia", Scope::Any)]);
    }
}
