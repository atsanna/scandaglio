// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Configurazioni da confrontare in una valutazione: "nome: sezione.chiave=valore …".
//! "base" (o un nome senza valori) è la configurazione in uso così com'è.

use crate::config::Config;
use anyhow::{bail, Result};

#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    pub name: String,
    /// Valori cambiati: ("sezione.chiave", valore come in TOML).
    pub overrides: Vec<(String, String)>,
}

impl Variant {
    /// "reranker: rerank.enabled=true rerank.weight=0.5" (anche separati da virgole);
    /// senza nome, il nome sono i valori stessi.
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
                    // Solo un nome, senza valori: la configurazione in uso.
                    return Ok(Variant { name: item.to_string(), overrides });
                }
                bail!("«{item}»: atteso sezione.chiave=valore");
            };
            let k = k.trim();
            if k.is_empty() || !k.contains('.') || v.trim().is_empty() {
                bail!("«{item}»: atteso sezione.chiave=valore");
            }
            overrides.push((k.to_string(), v.trim().to_string()));
        }
        let name = if name.is_empty() { overrides.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ") } else { name };
        if name.is_empty() {
            bail!("configurazione vuota");
        }
        Ok(Variant { name, overrides })
    }

    /// I valori cambiati, come testo: "rerank.enabled=true rerank.weight=0.5".
    pub fn describe(&self) -> String {
        self.overrides.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ")
    }

    /// La configurazione di questa variante: il file `text` con i valori cambiati;
    /// cartella dei dati e percorsi restano quelli di `current`.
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

/// Tutte le varianti, controllate; nomi doppi non ammessi.
pub fn parse_all(specs: &[String]) -> Result<Vec<Variant>> {
    let mut out: Vec<Variant> = Vec::new();
    for s in specs.iter().filter(|s| !s.trim().is_empty()) {
        let v = Variant::parse(s)?;
        if out.iter().any(|o| o.name == v.name) {
            bail!("due configurazioni si chiamano «{}»", v.name);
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
    fn forme_ammesse() {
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
    fn elenco_e_configurazione() {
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
