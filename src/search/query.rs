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
}

pub(crate) const OPERATORS: &[&str] = &[
    "site", "lang", "before", "after", "intitle", "inurl", "intext", "allintitle", "allinurl",
    "allintext",
];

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
                "site" => {
                    let r = val.split("://").last().unwrap_or(&val);
                    let r = r.split('/').next().unwrap_or(r).to_lowercase();
                    if !r.is_empty() {
                        pq.site = Some(r);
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
                    if t.chars().count() > 1 && t.starts_with('-') {
                        pq.excluded.push(t[1..].to_string());
                    } else {
                        push_word(&mut pq, Word { text: t, scope: all_scope }, &mut join_next);
                    }
                }
            }
        }
        pq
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
    }
}
