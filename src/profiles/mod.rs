// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Ranking profiles: saved rules ("Recent news", "No commerce"…) that the
//! searcher picks for a search. Each profile combines filters (sites,
//! languages, file and page types, age, words in the URL), site weights and
//! changed ranking values in the same form as the evaluation
//! ("search.pagerank_weight=0.2").
//!
//! They live in data/profili.toml (store): a TOML file because a profile is made
//! of lists, is easy to read and fix by hand and can be copied from one
//! installation to another, like the evaluation test set. If the file is missing,
//! the example profiles embedded in the executable apply (the project's profili.toml).
//! The checks live in rules, the changed values in overrides; search applies them
//! in search::profile (filters) and search::run (weights).

pub mod overrides;
pub mod rules;
pub mod store;

use crate::config::Config;
use crate::search::Boosts;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Weight of a site or of a list of sites (including subdomains).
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
    /// Name in the other interface languages (code → name).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub descriptions: BTreeMap<String, String>,
    /// Only these sites (and their subdomains).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sites: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_sites: Vec<String>,
    /// Only pages in these languages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub langs: Vec<String>,
    /// Only these file types (html, pdf…).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filetypes: Vec<String>,
    /// Page types from structured data (video, product, recipe, event).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_kinds: Vec<String>,
    /// Only pages published in the last N days (0 = no limit).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub max_age_days: u32,
    /// Words in the URL ("/blog/"): at least one must be present.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boosts: Vec<SiteBoost>,
    /// Changed ranking values: "section.key=value …".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub weights: String,
}

impl Profile {
    /// The name in the interface language, if there is one, otherwise the main one.
    pub fn label(&self, lang: &str) -> &str {
        self.names.get(lang).filter(|s| !s.trim().is_empty()).unwrap_or(&self.name)
    }

    pub fn about(&self, lang: &str) -> &str {
        self.descriptions.get(lang).filter(|s| !s.trim().is_empty()).unwrap_or(&self.description)
    }

    /// Whether the profile removes pages from the results (besides reordering them).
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

    /// Site weights of the profile; if a site appears more than once, the last one wins.
    pub fn site_weights(&self) -> Boosts {
        Boosts::from_weights(self.boosts.iter().flat_map(|b| b.sites.iter().map(move |s| (s.clone(), b.weight))))
    }
}

/// A profile ready for a search: the configuration with its changed values
/// (if it changes any) and its site weights.
pub struct Active {
    pub profile: Arc<Profile>,
    pub config: Option<Arc<Config>>,
    pub boosts: Boosts,
    /// Fingerprint of the rules, to tell searches apart in the cache.
    stamp: u64,
}

impl Active {
    /// Prepares the profile on top of the `base` configuration (the one in use).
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

/// The key of the profile to use: the one in the URL (pr=), otherwise the one
/// in the settings (cookie), otherwise `profiles.default`.
/// "-" (or an empty pr=) means no profile; in the cookie, empty means
/// "the site's default".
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

/// Value of pr= (and of the cookie) for "no profile".
pub const NONE: &str = "-";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_choice() {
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
    fn names_and_filters() {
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
    fn active_profile() {
        let base = Config::default();
        let p = Profile { key: "x".into(), name: "X".into(), weights: "search.pagerank_weight=0.9".into(), ..Default::default() };
        let a = Active::new(Arc::new(p), &base).unwrap();
        assert_eq!(a.config.as_ref().unwrap().search.pagerank_weight, 0.9);
        assert!(format!("{a:?}").starts_with("Profilo(x:"));
        let plain = Active::new(Arc::new(Profile { key: "y".into(), name: "Y".into(), ..Default::default() }), &base).unwrap();
        assert!(plain.config.is_none());
    }
}
