// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! The judgments file (data/valutazione.toml): the test queries with their
//! expected results and grades. It is written by hand or from the administration;
//! if it is missing, the one embedded in the executable is used (the project's
//! valutazione.toml), which is copied into the data folder on the first run.

use super::pattern::{Expected, Kind};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub const FILE: &str = "valutazione.toml";
/// The starting set, embedded in the executable.
pub const SEED: &str = include_str!("../../valutazione.toml");

/// Query type: looking for a specific site, or for information.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryKind {
    Nav,
    Info,
}

impl QueryKind {
    pub const ALL: [QueryKind; 2] = [QueryKind::Nav, QueryKind::Info];

    pub fn key(self) -> &'static str {
        match self {
            QueryKind::Nav => "nav",
            QueryKind::Info => "info",
        }
    }

    pub fn from_key(s: &str) -> Option<QueryKind> {
        QueryKind::ALL.into_iter().find(|k| k.key() == s)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub text: String,
    /// Searcher's language (two-letter code): it is the interface language in the test query.
    pub lang: String,
    pub kind: QueryKind,
    pub notes: String,
    /// Empty: the index has no good answer (we check that the engine does not make one up).
    pub expected: Vec<Expected>,
}

impl Query {
    /// Identity of the query across runs: language and text.
    pub fn id(&self) -> String {
        id_of(&self.lang, &self.text)
    }
}

pub fn id_of(lang: &str, text: &str) -> String {
    format!("{}:{}", lang.trim().to_lowercase(), text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    #[serde(default)]
    query: Vec<RawQuery>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawQuery {
    text: String,
    lang: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    expected: Vec<RawExpected>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExpected {
    url: Option<String>,
    prefix: Option<String>,
    host: Option<String>,
    grade: u8,
}

/// Checks a query (text, language, grades) before accepting it.
pub fn check(q: &Query) -> Result<()> {
    let where_ = q.text.trim();
    anyhow::ensure!(!where_.is_empty(), "a query without text");
    anyhow::ensure!(
        (2..=3).contains(&q.lang.len()) && q.lang.chars().all(|c| c.is_ascii_lowercase()),
        "'{where_}': invalid language '{}' (two-letter code, for example it)",
        q.lang
    );
    for e in &q.expected {
        anyhow::ensure!((1..=3).contains(&e.grade), "'{where_}': the grade ranges from 1 to 3, not {}", e.grade);
        anyhow::ensure!(!e.value.trim().is_empty(), "'{where_}': empty expected result");
    }
    Ok(())
}

pub fn parse(text: &str) -> Result<Vec<Query>> {
    let raw: RawFile = toml::from_str(text)?;
    let mut out: Vec<Query> = Vec::with_capacity(raw.query.len());
    for r in raw.query {
        let kind = match r.kind.as_deref() {
            None => QueryKind::Info,
            Some(k) => QueryKind::from_key(k).with_context(|| format!("'{}': unknown kind '{k}' (nav or info)", r.text))?,
        };
        let mut expected = Vec::new();
        for e in r.expected {
            let (kind, value) = match (e.url, e.prefix, e.host) {
                (Some(v), None, None) => (Kind::Url, v),
                (None, Some(v), None) => (Kind::Prefix, v),
                (None, None, Some(v)) => (Kind::Host, v),
                _ => bail!("'{}': each expected result has exactly one of url, prefix and host", r.text),
            };
            expected.push(Expected { kind, value: value.trim().to_string(), grade: e.grade });
        }
        let q = Query { text: r.text.trim().to_string(), lang: r.lang.trim().to_lowercase(), kind, notes: r.notes.trim().to_string(), expected };
        check(&q)?;
        anyhow::ensure!(!out.iter().any(|o| o.id() == q.id()), "'{}' ({}) appears twice", q.text, q.lang);
        out.push(q);
    }
    Ok(out)
}

/// A TOML string with the right quotes and escapes.
fn quoted(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

const HEADER: &str = "# Scandaglio ranking test set (scandaglio evaluate).
#
# Each [[query]] is a search: text, lang (searcher's language), kind (nav =
# looking for a specific site, info = looking for information), notes, and the
# expected results with their grade (1 useful, 2 very useful, 3 the right answer):
#   { url = \"https://…\", grade = 3 }       one specific page
#   { prefix = \"https://…/\", grade = 2 }   pages whose address starts like this
#   { host = \"example.com\", grade = 1 }    every page of the site (and subdomains)
# http/https, «www.» and the trailing slash don't count. A search without
# expected results says the index has no good answer: we check that the engine
# doesn't make one up, but it doesn't count in the averages.
# Saving from the administration rewrites the file: comments outside the notes
# field are not kept.
";

/// The file text, in a form that is easy to read and edit by hand.
pub fn to_toml(queries: &[Query]) -> String {
    let mut s = String::from(HEADER);
    for q in queries {
        s.push_str(&format!("\n[[query]]\ntext = {}\nlang = {}\nkind = {}\n", quoted(&q.text), quoted(&q.lang), quoted(q.kind.key())));
        if !q.notes.is_empty() {
            s.push_str(&format!("notes = {}\n", quoted(&q.notes)));
        }
        if q.expected.is_empty() {
            s.push_str("expected = []\n");
            continue;
        }
        s.push_str("expected = [\n");
        for e in &q.expected {
            s.push_str(&format!("  {{ {} = {}, grade = {} }},\n", e.kind.key(), quoted(&e.value), e.grade));
        }
        s.push_str("]\n");
    }
    s
}

pub fn path(data: &Path) -> PathBuf {
    data.join(FILE)
}

/// The queries in the data folder's file, or the starting ones if it is missing.
pub fn load(data: &Path) -> Result<Vec<Query>> {
    let p = path(data);
    match std::fs::read_to_string(&p) {
        Ok(text) => parse(&text).with_context(|| format!("error in {}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => parse(SEED).context("invalid starting set"),
        Err(e) => Err(e).with_context(|| format!("reading {}", p.display())),
    }
}

/// Copies the starting set into the data folder, if the file is missing.
pub fn ensure(data: &Path) -> Result<()> {
    let p = path(data);
    if !p.exists() {
        std::fs::create_dir_all(data)?;
        write_atomic(&p, SEED)?;
    }
    Ok(())
}

/// Writes the queries (temporary file, then rename: readers see the old file
/// or the new one, never a half-written one).
pub fn save(data: &Path, queries: &[Query]) -> Result<()> {
    for q in queries {
        check(q)?;
    }
    let text = to_toml(queries);
    parse(&text).context("invalid judgments file")?;
    write_atomic(&path(data), &text)
}

fn write_atomic(p: &Path, text: &str) -> Result<()> {
    let tmp = p.with_extension("toml.tmp");
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, p).with_context(|| format!("writing {}", p.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starting_set_is_valid() {
        let qs = parse(SEED).unwrap();
        assert!(qs.len() >= 90, "{} queries", qs.len());
        assert!(qs.iter().any(|q| q.expected.is_empty()), "no query without an answer");
        assert!(qs.iter().any(|q| q.lang != "it"));
        // Written and read back, it stays the same.
        assert_eq!(parse(&to_toml(&qs)).unwrap(), qs);
    }

    #[test]
    fn format_and_errors() {
        let t = r#"
[[query]]
text = "  comune di  cagliari "
lang = "IT"
kind = "nav"
expected = [ { host = "comune.cagliari.it", grade = 3 }, { url = "https://x.it/\"a\"", grade = 1 } ]

[[query]]
text = "senza risposta"
lang = "en"
"#;
        let qs = parse(t).unwrap();
        assert_eq!(qs[0].text, "comune di  cagliari");
        assert_eq!(qs[0].id(), "it:comune di cagliari");
        assert_eq!(qs[0].kind, QueryKind::Nav);
        assert_eq!(qs[0].expected[0].kind, Kind::Host);
        assert_eq!(qs[1].kind, QueryKind::Info);
        assert!(qs[1].expected.is_empty());
        assert_eq!(parse(&to_toml(&qs)).unwrap(), qs);
        let bad = |s: &str| parse(s).is_err();
        assert!(bad("[[query]]\ntext = \"a\"\nlang = \"it\"\nexpected = [ { host = \"a.it\", url = \"b\", grade = 1 } ]"));
        assert!(bad("[[query]]\ntext = \"a\"\nlang = \"it\"\nexpected = [ { host = \"a.it\", grade = 4 } ]"));
        assert!(bad("[[query]]\ntext = \"a\"\nlang = \"italiano\""));
        assert!(bad("[[query]]\ntext = \"a\"\nlang = \"it\"\nkind = \"boh\""));
        assert!(bad("[[query]]\ntext = \"a\"\nlang = \"it\"\n[[query]]\ntext = \"A\"\nlang = \"it\""));
        assert!(bad("[[query]]\ntext = \"a\"\nlang = \"it\"\nvoto = 1"));
    }

    #[test]
    fn atomic_save() {
        let dir = std::env::temp_dir().join(format!("scandaglio-valutazione-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(load(&dir).unwrap(), parse(SEED).unwrap());
        ensure(&dir).unwrap();
        assert!(path(&dir).exists());
        let q = Query { text: "prova".into(), lang: "it".into(), kind: QueryKind::Info, notes: "n".into(), expected: vec![] };
        save(&dir, std::slice::from_ref(&q)).unwrap();
        assert_eq!(load(&dir).unwrap(), vec![q]);
        assert!(!dir.join("valutazione.toml.tmp").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
