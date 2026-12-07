// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Valori di ordinamento cambiati da un profilo: "search.pagerank_weight=0.2
//! rerank.enabled=true", nella stessa forma delle configurazioni della
//! valutazione (eval::variant). Sono ammessi i numeri e i sì/no delle sezioni
//! [search], [semantic] e [rerank], tranne quelli di `profiles.locked`.
//! Le opzioni si riconoscono dalla sezione stessa: una nuova opzione di
//! ordinamento è subito utilizzabile dai profili, senza toccare questo file.

use crate::config::Config;
use anyhow::{bail, Context, Result};
use serde::de::DeserializeOwned;
use serde::Serialize;
use toml::Value;

/// Le coppie ("sezione.chiave", valore) di un testo; vuoto = nessuna.
pub fn parse(spec: &str) -> Result<Vec<(String, String)>> {
    if spec.trim().is_empty() {
        return Ok(vec![]);
    }
    let v = crate::eval::variant::Variant::parse(spec)?;
    anyhow::ensure!(!v.overrides.is_empty(), "«{}»: atteso sezione.chiave=valore", spec.trim());
    Ok(v.overrides)
}

/// Il testo delle coppie, come si scrive nel profilo.
pub fn describe(pairs: &[(String, String)]) -> String {
    pairs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ")
}

/// La configurazione `base` con i valori cambiati, controllata.
pub fn apply(base: &Config, pairs: &[(String, String)], locked: &[String]) -> Result<Config> {
    let mut cfg = base.clone();
    for (name, raw) in pairs {
        let (section, key) = name.split_once('.').with_context(|| format!("«{name}»: atteso sezione.chiave"))?;
        if locked.iter().any(|l| l.trim() == name) {
            bail!("{name}: non riguarda l'ordinamento, un profilo non può cambiarla");
        }
        match section {
            "search" => cfg.search = patch(&cfg.search, name, key, raw)?,
            "semantic" => cfg.semantic = patch(&cfg.semantic, name, key, raw)?,
            "rerank" => cfg.rerank = patch(&cfg.rerank, name, key, raw)?,
            _ => bail!("{name}: un profilo cambia solo le opzioni di [search], [semantic] e [rerank]"),
        }
    }
    cfg.validate()?;
    Ok(cfg)
}

/// Le opzioni che un profilo può cambiare, con il valore attuale (per i suggerimenti).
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

/// Una sezione con un valore cambiato, passando dal suo TOML: vale per ogni
/// opzione della sezione, anche quelle aggiunte dopo.
fn patch<T: Serialize + DeserializeOwned>(section: &T, name: &str, key: &str, raw: &str) -> Result<T> {
    let Value::Table(mut t) = Value::try_from(section)? else { bail!("{name}: sezione non leggibile") };
    let old = t.get(key).with_context(|| format!("opzione sconosciuta: {name}"))?;
    let new = toml::from_str::<toml::Table>(&format!("v = {}", raw.trim())).ok().and_then(|mut t| t.remove("v"));
    let value = match (old, new) {
        (Value::Boolean(_), Some(v @ Value::Boolean(_))) => v,
        (Value::Integer(_), Some(v @ Value::Integer(_))) => v,
        (Value::Float(_), Some(Value::Float(f))) => Value::Float(f),
        (Value::Float(_), Some(Value::Integer(i))) => Value::Float(i as f64),
        (Value::Boolean(_), _) => bail!("{name}: atteso true o false, non «{raw}»"),
        (Value::Integer(_), _) => bail!("{name}: atteso un numero intero, non «{raw}»"),
        (Value::Float(_), _) => bail!("{name}: atteso un numero, non «{raw}»"),
        _ => bail!("{name}: un profilo cambia solo numeri e sì/no"),
    };
    t.insert(key.to_string(), value);
    Value::Table(t).try_into().with_context(|| format!("{name}: valore «{raw}» non valido"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locked() -> Vec<String> {
        Config::default().profiles.locked
    }

    #[test]
    fn forma_della_valutazione() {
        assert!(parse("").unwrap().is_empty());
        let p = parse("search.pagerank_weight=0.2, rerank.enabled=true").unwrap();
        assert_eq!(p, vec![("search.pagerank_weight".into(), "0.2".into()), ("rerank.enabled".into(), "true".into())]);
        assert_eq!(describe(&p), "search.pagerank_weight=0.2 rerank.enabled=true");
        assert!(parse("pagerank").is_err());
        assert!(parse("search.pagerank_weight").is_err());
    }

    #[test]
    fn valori_ammessi() {
        let base = Config::default();
        let o = |s: &str| parse(s).unwrap();
        let cfg = apply(&base, &o("search.pagerank_weight=1 search.freshness_all_tabs=true rerank.top_n=20 semantic.enabled=false"), &locked()).unwrap();
        assert_eq!(cfg.search.pagerank_weight, 1.0);
        assert!(cfg.search.freshness_all_tabs);
        assert_eq!(cfg.rerank.top_n, 20);
        assert!(!cfg.semantic.enabled);
        // Il resto non cambia, e la configurazione di partenza nemmeno.
        assert_eq!(cfg.search.weight_title, base.search.weight_title);
        assert_eq!(base.rerank.top_n, Config::default().rerank.top_n);
    }

    #[test]
    fn valori_rifiutati() {
        let base = Config::default();
        let bad = |s: &str| apply(&base, &parse(s).unwrap(), &locked()).is_err();
        assert!(bad("search.pagerank_pesi=1"), "opzione sconosciuta");
        assert!(bad("crawl.max_pages=5"), "sezione che non riguarda l'ordinamento");
        assert!(bad("search.results_per_page=50"), "opzione bloccata");
        assert!(bad("rerank.model=altro"), "testo, non numero");
        assert!(bad("search.freshness_all_tabs=2"), "sì/no");
        assert!(bad("rerank.top_n=1.5"), "intero");
        assert!(bad("rerank.top_n=-3"), "intero senza segno");
        assert!(bad("rerank.weight=3"), "fuori dai limiti di validate()");
    }

    #[test]
    fn elenco_delle_opzioni() {
        let names: Vec<String> = allowed(&Config::default()).into_iter().map(|(n, _)| n).collect();
        assert!(names.contains(&"search.tracker_weight".to_string()));
        assert!(names.contains(&"rerank.enabled".to_string()));
        assert!(!names.contains(&"search.results_per_page".to_string()));
        assert!(!names.contains(&"rerank.model".to_string()));
    }
}
