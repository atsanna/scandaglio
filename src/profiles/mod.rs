// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Profili di ordinamento: regole salvate («Notizie recenti», «Senza
//! commercio»…) che chi cerca sceglie per una ricerca. Ogni profilo combina
//! filtri (siti, lingue, tipi di file e di pagina, età, parole dell'indirizzo),
//! pesi di siti e valori di ordinamento cambiati nella forma della valutazione
//! ("search.pagerank_weight=0.2").
//!
//! Stanno in data/profili.toml (store): un file TOML perché un profilo è fatto
//! di elenchi, si legge e si corregge bene a mano e si copia da un'installazione
//! all'altra, come l'insieme di prova della valutazione. Se il file manca valgono
//! quelli di esempio inclusi nell'eseguibile (profili.toml del progetto).
//! I controlli stanno in rules, i valori cambiati in overrides; la ricerca li
//! applica in search::profile (filtri) e search::run (pesi).

pub mod overrides;
pub mod rules;
pub mod store;

use crate::config::Config;
use crate::search::Boosts;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Peso di un sito o di un elenco di siti (con i sottodomini).
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct SiteBoost {
    pub sites: Vec<String>,
    pub weight: f32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub key: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Nome nelle altre lingue dell'interfaccia (codice → nome).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub descriptions: BTreeMap<String, String>,
    /// Solo questi siti (e i loro sottodomini).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sites: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_sites: Vec<String>,
    /// Solo pagine in queste lingue.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub langs: Vec<String>,
    /// Solo questi tipi di file (html, pdf…).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filetypes: Vec<String>,
    /// Tipi di pagina dai dati strutturati (video, prodotto, ricetta, evento).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_kinds: Vec<String>,
    /// Solo pagine pubblicate negli ultimi giorni (0 = nessun limite).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub max_age_days: u32,
    /// Parole dell'indirizzo ("/blog/"): almeno una deve esserci.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boosts: Vec<SiteBoost>,
    /// Valori di ordinamento cambiati: "sezione.chiave=valore …".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub weights: String,
}

impl Profile {
    /// Il nome nella lingua dell'interfaccia, se c'è, altrimenti quello principale.
    pub fn label(&self, lang: &str) -> &str {
        self.names.get(lang).filter(|s| !s.trim().is_empty()).unwrap_or(&self.name)
    }

    pub fn about(&self, lang: &str) -> &str {
        self.descriptions.get(lang).filter(|s| !s.trim().is_empty()).unwrap_or(&self.description)
    }

    /// Il profilo toglie pagine dai risultati (oltre a cambiarne l'ordine).
    pub fn has_filters(&self) -> bool {
        !(self.sites.is_empty()
            && self.exclude_sites.is_empty()
            && self.langs.is_empty()
            && self.filetypes.is_empty()
            && self.kinds.is_empty()
            && self.exclude_kinds.is_empty()
            && self.max_age_days == 0
            && self.paths.is_empty()
            && self.exclude_paths.is_empty())
    }

    /// Pesi dei siti del profilo; se un sito compare più volte vale l'ultimo.
    pub fn site_weights(&self) -> Boosts {
        Boosts::from_weights(self.boosts.iter().flat_map(|b| b.sites.iter().map(move |s| (s.clone(), b.weight))))
    }
}

/// Un profilo pronto per una ricerca: la configurazione con i suoi valori
/// cambiati (se ne cambia) e i pesi dei suoi siti.
pub struct Active {
    pub profile: Arc<Profile>,
    pub config: Option<Arc<Config>>,
    pub boosts: Boosts,
    /// Impronta delle regole, per distinguere le ricerche nella cache.
    stamp: u64,
}

impl Active {
    /// Prepara il profilo sulla configurazione `base` (quella in uso).
    pub fn new(profile: Arc<Profile>, base: &Config) -> Result<Active> {
        let pairs = overrides::parse(&profile.weights)?;
        let config = if pairs.is_empty() { None } else { Some(Arc::new(overrides::apply(base, &pairs, &base.profiles.locked)?)) };
        let stamp = crate::text::fnv64(&format!("{profile:?}"));
        Ok(Active { boosts: profile.site_weights(), profile, config, stamp })
    }

    pub fn key(&self) -> &str {
        &self.profile.key
    }
}

impl std::fmt::Debug for Active {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Profilo({}:{:x})", self.profile.key, self.stamp)
    }
}

/// La chiave del profilo da usare: quella dell'indirizzo (pr=), altrimenti
/// quella delle impostazioni (cookie), altrimenti `profiles.default`.
/// "-" (o pr= vuoto) vuol dire nessun profilo; nel cookie il vuoto vuol dire
/// «quello predefinito del sito».
pub fn choose<'a>(url: Option<&'a str>, cookie: Option<&'a str>, default: &'a str) -> Option<&'a str> {
    let pick = match url.map(str::trim) {
        Some(u) => u,
        None => match cookie.map(str::trim) {
            Some(c) if !c.is_empty() => c,
            _ => default.trim(),
        },
    };
    (!pick.is_empty() && pick != NONE).then_some(pick)
}

/// Valore di pr= (e del cookie) per «nessun profilo».
pub const NONE: &str = "-";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scelta_del_profilo() {
        assert_eq!(choose(None, None, ""), None);
        assert_eq!(choose(None, None, "notizie"), Some("notizie"));
        assert_eq!(choose(None, Some(""), "notizie"), Some("notizie"));
        assert_eq!(choose(None, Some("blog"), "notizie"), Some("blog"));
        assert_eq!(choose(None, Some("-"), "notizie"), None);
        assert_eq!(choose(Some("educativi"), Some("blog"), "notizie"), Some("educativi"));
        assert_eq!(choose(Some("-"), Some("blog"), "notizie"), None);
        assert_eq!(choose(Some(""), Some("blog"), "notizie"), None);
    }

    #[test]
    fn nomi_e_filtri() {
        let mut p = Profile { key: "x".into(), name: "Notizie".into(), ..Default::default() };
        p.names.insert("en".into(), "News".into());
        assert_eq!(p.label("en"), "News");
        assert_eq!(p.label("fr"), "Notizie");
        assert!(!p.has_filters());
        p.boosts.push(SiteBoost { sites: vec!["a.it".into(), "b.it".into()], weight: 2.0 });
        assert!(!p.has_filters());
        assert_eq!(p.site_weights().weight_for("www.b.it"), 2.0);
        p.max_age_days = 30;
        assert!(p.has_filters());
    }

    #[test]
    fn profilo_attivo() {
        let base = Config::default();
        let p = Profile { key: "x".into(), name: "X".into(), weights: "search.pagerank_weight=0.9".into(), ..Default::default() };
        let a = Active::new(Arc::new(p), &base).unwrap();
        assert_eq!(a.config.as_ref().unwrap().search.pagerank_weight, 0.9);
        assert!(format!("{a:?}").starts_with("Profilo(x:"));
        let plain = Active::new(Arc::new(Profile { key: "y".into(), name: "Y".into(), ..Default::default() }), &base).unwrap();
        assert!(plain.config.is_none());
    }
}
