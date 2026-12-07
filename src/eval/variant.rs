// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Configurations to compare in an evaluation: "name: section.key=value …".
//! "base" (or a name without values) is the configuration in use as it is.

use crate::config::Config;
use anyhow::{bail, Result};

#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    pub name: String,
    /// Changed values: ("section.key", value as in TOML).
    pub overrides: Vec<(String, String)>,
}

impl Variant {
    /// "reranker: rerank.enabled=true rerank.weight=0.5" (commas also separate);
    /// without a name, the name is the values themselves.
    pub fn parse(spec: &str) -> Result<Variant> {
        let spec = spec.trim();
        let (name, rest) = match spec.split_once(':') {
            Some((n, r)) if !n.contains('=') => (n.trim().to_string(), r),
            _ => (String::new(), spec),
        };
        let mut overrides = Vec::new();
        for item in rest.split([' ', ',', '\t']).map(str::trim).filter(|s| !s.is_empty()) {
            let Some((k, v)) = item.split_once('=') else {
                if overrides.is_empty() && name.is_empty() && rest.trim() == item {
                    // Only a name, without values: the configuration in use.
                    return Ok(Variant { name: item.to_string(), overrides });
                }
                bail!("'{item}': expected section.key=value");
            };
            let k = k.trim();
            if k.is_empty() || !k.contains('.') || v.trim().is_empty() {
                bail!("'{item}': expected section.key=value");
            }
            overrides.push((k.to_string(), v.trim().to_string()));
        }
        let name = if name.is_empty() { overrides.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ") } else { name };
        if name.is_empty() {
            bail!("empty configuration");
        }
        Ok(Variant { name, overrides })
    }

    /// The changed values, as text: "rerank.enabled=true rerank.weight=0.5".
    pub fn describe(&self) -> String {
        self.overrides.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ")
    }

    /// The configuration of this variant: the file `text` with the changed values;
    /// data folder and paths stay those of `current`.
    pub fn config(&self, text: &str, current: &Config) -> Result<Config> {
        if self.overrides.is_empty() {
            return Ok(current.clone());
        }
        let mut cfg = crate::config::parse_with(text, &self.overrides)?;
        cfg.data = current.data.clone();
        cfg.crawl.seeds = current.crawl.seeds.clone();
        Ok(cfg)
    }
}

/// All variants, checked; duplicate names are not allowed.
pub fn parse_all(specs: &[String]) -> Result<Vec<Variant>> {
    let mut out: Vec<Variant> = Vec::new();
    for s in specs.iter().filter(|s| !s.trim().is_empty()) {
        let v = Variant::parse(s)?;
        if out.iter().any(|o| o.name == v.name) {
            bail!("two configurations are named \"{}\"", v.name);
        }
        out.push(v);
    }
    if out.is_empty() {
        out.push(Variant { name: "base".into(), overrides: vec![] });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_forms() {
        assert_eq!(Variant::parse("base").unwrap(), Variant { name: "base".into(), overrides: vec![] });
        let v = Variant::parse("reranker 0.5: rerank.enabled=true, rerank.weight=0.5").unwrap();
        assert_eq!(v.name, "reranker 0.5");
        assert_eq!(v.overrides, vec![("rerank.enabled".into(), "true".into()), ("rerank.weight".into(), "0.5".into())]);
        assert_eq!(v.describe(), "rerank.enabled=true rerank.weight=0.5");
        let v = Variant::parse("semantic.enabled=false").unwrap();
        assert_eq!(v.name, "semantic.enabled=false");
        assert!(Variant::parse("nome: rerank").is_err());
        assert!(Variant::parse("nome: weight=1").is_err());
        assert!(Variant::parse("due parole").is_err());
        assert!(Variant::parse("").is_err());
    }

    #[test]
    fn list_and_configuration() {
        assert_eq!(parse_all(&[]).unwrap()[0].name, "base");
        assert!(parse_all(&["a: rerank.enabled=true".into(), "a: rerank.enabled=false".into()]).is_err());
        let cur = Config::default();
        let v = Variant::parse("r: rerank.enabled=true rerank.top_n=20").unwrap();
        let cfg = v.config("", &cur).unwrap();
        assert!(cfg.rerank.enabled);
        assert_eq!(cfg.rerank.top_n, 20);
        assert!(Variant::parse("r: rerank.boh=1").unwrap().config("", &cur).is_err());
    }
}
