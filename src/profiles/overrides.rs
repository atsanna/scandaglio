// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Ranking values changed by a profile: "search.pagerank_weight=0.2
//! rerank.enabled=true", in the same form as the evaluation configurations
//! (eval::variant). Numbers and yes/no values of the [search], [semantic] and
//! [rerank] sections are allowed, except those in `profiles.locked`.
//! Options are discovered from the section itself: a new ranking option is
//! immediately usable by profiles, without touching this file.

use crate::config::Config;
use anyhow::{bail, Context, Result};
use serde::de::DeserializeOwned;
use serde::Serialize;
use toml::Value;

/// The ("section.key", value) pairs of a text; empty = none.
pub fn parse(spec: &str) -> Result<Vec<(String, String)>> {
    if spec.trim().is_empty() {
        return Ok(vec![]);
    }
    let v = crate::eval::variant::Variant::parse(spec)?;
    anyhow::ensure!(!v.overrides.is_empty(), "'{}': expected section.key=value", spec.trim());
    Ok(v.overrides)
}

/// The text of the pairs, as written in the profile.
pub fn describe(pairs: &[(String, String)]) -> String {
    pairs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ")
}

/// The `base` configuration with the changed values, checked.
pub fn apply(base: &Config, pairs: &[(String, String)], locked: &[String]) -> Result<Config> {
    let mut cfg = base.clone();
    for (name, raw) in pairs {
        let (section, key) = name.split_once('.').with_context(|| format!("'{name}': expected section.key"))?;
        if locked.iter().any(|l| l.trim() == name) {
            bail!("{name}: not a ranking option, a profile cannot change it");
        }
        match section {
            "search" => cfg.search = patch(&cfg.search, name, key, raw)?,
            "semantic" => cfg.semantic = patch(&cfg.semantic, name, key, raw)?,
            "rerank" => cfg.rerank = patch(&cfg.rerank, name, key, raw)?,
            _ => bail!("{name}: a profile can only change options of [search], [semantic] and [rerank]"),
        }
    }
    cfg.validate()?;
    Ok(cfg)
}

/// The options a profile can change, with their current value (for suggestions).
pub fn allowed(cfg: &Config) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut add = |section: &str, v: Option<Value>| {
        let Some(Value::Table(t)) = v else { return };
        for (k, v) in t {
            let name = format!("{section}.{k}");
            let ranking = matches!(v, Value::Boolean(_) | Value::Integer(_) | Value::Float(_));
            if ranking && !cfg.profiles.locked.iter().any(|l| l.trim() == name) {
                out.push((name, v.to_string()));
            }
        }
    };
    add("search", Value::try_from(&cfg.search).ok());
    add("semantic", Value::try_from(&cfg.semantic).ok());
    add("rerank", Value::try_from(&cfg.rerank).ok());
    out
}

/// A section with one value changed, going through its TOML: works for every
/// option of the section, including those added later.
fn patch<T: Serialize + DeserializeOwned>(section: &T, name: &str, key: &str, raw: &str) -> Result<T> {
    let Value::Table(mut t) = Value::try_from(section)? else { bail!("{name}: unreadable section") };
    let old = t.get(key).with_context(|| format!("unknown option: {name}"))?;
    let new = toml::from_str::<toml::Table>(&format!("v = {}", raw.trim())).ok().and_then(|mut t| t.remove("v"));
    let value = match (old, new) {
        (Value::Boolean(_), Some(v @ Value::Boolean(_))) => v,
        (Value::Integer(_), Some(v @ Value::Integer(_))) => v,
        (Value::Float(_), Some(Value::Float(f))) => Value::Float(f),
        (Value::Float(_), Some(Value::Integer(i))) => Value::Float(i as f64),
        (Value::Boolean(_), _) => bail!("{name}: expected true or false, not '{raw}'"),
        (Value::Integer(_), _) => bail!("{name}: expected an integer, not '{raw}'"),
        (Value::Float(_), _) => bail!("{name}: expected a number, not '{raw}'"),
        _ => bail!("{name}: a profile only changes numbers and yes/no values"),
    };
    t.insert(key.to_string(), value);
    Value::Table(t).try_into().with_context(|| format!("{name}: invalid value '{raw}'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locked() -> Vec<String> {
        Config::default().profiles.locked
    }

    #[test]
    fn evaluation_form() {
        assert!(parse("").unwrap().is_empty());
        let p = parse("search.pagerank_weight=0.2, rerank.enabled=true").unwrap();
        assert_eq!(p, vec![("search.pagerank_weight".into(), "0.2".into()), ("rerank.enabled".into(), "true".into())]);
        assert_eq!(describe(&p), "search.pagerank_weight=0.2 rerank.enabled=true");
        assert!(parse("pagerank").is_err());
        assert!(parse("search.pagerank_weight").is_err());
    }

    #[test]
    fn allowed_values() {
        let base = Config::default();
        let o = |s: &str| parse(s).unwrap();
        let cfg = apply(&base, &o("search.pagerank_weight=1 search.freshness_all_tabs=true rerank.top_n=20 semantic.enabled=false"), &locked()).unwrap();
        assert_eq!(cfg.search.pagerank_weight, 1.0);
        assert!(cfg.search.freshness_all_tabs);
        assert_eq!(cfg.rerank.top_n, 20);
        assert!(!cfg.semantic.enabled);
        // The rest does not change, and neither does the starting configuration.
        assert_eq!(cfg.search.weight_title, base.search.weight_title);
        assert_eq!(base.rerank.top_n, Config::default().rerank.top_n);
    }

    #[test]
    fn rejected_values() {
        let base = Config::default();
        let bad = |s: &str| apply(&base, &parse(s).unwrap(), &locked()).is_err();
        assert!(bad("search.pagerank_pesi=1"), "unknown option");
        assert!(bad("crawl.max_pages=5"), "section not about ranking");
        assert!(bad("search.results_per_page=50"), "locked option");
        assert!(bad("rerank.model=altro"), "text, not a number");
        assert!(bad("search.freshness_all_tabs=2"), "yes/no");
        assert!(bad("rerank.top_n=1.5"), "integer");
        assert!(bad("rerank.top_n=-3"), "unsigned integer");
        assert!(bad("rerank.weight=3"), "outside the limits of validate()");
    }

    #[test]
    fn option_list() {
        let names: Vec<String> = allowed(&Config::default()).into_iter().map(|(n, _)| n).collect();
        assert!(names.contains(&"search.tracker_weight".to_string()));
        assert!(names.contains(&"rerank.enabled".to_string()));
        assert!(!names.contains(&"search.results_per_page".to_string()));
        assert!(!names.contains(&"rerank.model".to_string()));
    }
}
