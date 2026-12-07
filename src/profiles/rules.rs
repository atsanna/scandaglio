// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Checking and cleaning a profile before accepting it: key, sites, languages,
//! types, URL words, weights and ranking values.

use super::{overrides, Profile};
use crate::config::Config;
use anyhow::{bail, ensure, Result};

/// Maximum entries in each list (sites, words…): beyond this the query gets heavy.
pub const MAX_ITEMS: usize = 300;
/// Maximum weight of a site (as on the Site weights page).
pub const MAX_WEIGHT: f32 = 10.0;
/// Page types recognized from structured data (index::write, parse::rich).
pub const KINDS: [&str; 4] = ["video", "prodotto", "ricetta", "evento"];
/// File types in the index.
pub const FILETYPES: [&str; 11] = ["html", "pdf", "doc", "docx", "odt", "txt", "rtf", "xls", "xlsx", "ppt", "pptx"];

/// The words of a URL fragment ("/news/sport/" → news, sport), split as the
/// index splits them (anything that is not a letter or digit separates).
pub fn path_words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// A valid key: lowercase letters, digits, - and _, from 1 to 40 characters.
pub fn valid_key(k: &str) -> bool {
    (1..=40).contains(&k.len()) && k != super::NONE && k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn clean_list(name: &str, v: &mut Vec<String>, f: impl Fn(&str) -> Option<String>) -> Result<()> {
    ensure!(v.len() <= MAX_ITEMS, "{name}: at most {MAX_ITEMS} entries");
    let mut out: Vec<String> = Vec::with_capacity(v.len());
    for raw in v.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let Some(x) = f(raw) else { bail!("{name}: '{raw}' is not valid") };
        if !out.contains(&x) {
            out.push(x);
        }
    }
    *v = out;
    Ok(())
}

fn site(s: &str) -> Option<String> {
    crate::settings::normalize_site(s)
}

fn lang(s: &str) -> Option<String> {
    let s = s.to_lowercase();
    ((2..=3).contains(&s.len()) && s.chars().all(|c| c.is_ascii_lowercase())).then_some(s)
}

fn word(s: &str) -> Option<String> {
    let s = s.trim_start_matches('.').to_lowercase();
    ((1..=20).contains(&s.len()) && s.chars().all(char::is_alphanumeric)).then_some(s)
}

fn path(s: &str) -> Option<String> {
    (!path_words(s).is_empty() && s.len() <= 100).then(|| s.to_string())
}

/// Cleans the profile (spaces, duplicates, sites written as URLs) and checks
/// it; the ranking values are tried on the configuration `cfg`.
pub fn check(p: &mut Profile, cfg: &Config) -> Result<()> {
    p.key = p.key.trim().to_lowercase();
    p.name = p.name.trim().to_string();
    p.description = p.description.trim().to_string();
    ensure!(valid_key(&p.key), "invalid key '{}': lowercase letters, digits, - and _ (at most 40)", p.key);
    ensure!(!p.name.is_empty(), "the profile '{}' has no name", p.key);
    ensure!(p.name.chars().count() <= 60, "name too long (at most 60 characters)");
    for m in [&mut p.names, &mut p.descriptions] {
        m.retain(|k, v| {
            *v = v.trim().to_string();
            !v.is_empty() && lang(k).is_some()
        });
    }
    let k = p.key.clone();
    let named = |what: &str| format!("{k}: {what}");
    clean_list(&named("sites"), &mut p.sites, site)?;
    clean_list(&named("exclude_sites"), &mut p.exclude_sites, site)?;
    clean_list(&named("langs"), &mut p.langs, lang)?;
    clean_list(&named("filetypes"), &mut p.filetypes, word)?;
    clean_list(&named("kinds"), &mut p.kinds, word)?;
    clean_list(&named("exclude_kinds"), &mut p.exclude_kinds, word)?;
    clean_list(&named("paths"), &mut p.paths, path)?;
    clean_list(&named("exclude_paths"), &mut p.exclude_paths, path)?;
    ensure!(p.max_age_days <= 36_500, "{k}: max_age_days at most 36500");
    ensure!(p.boosts.len() <= MAX_ITEMS, "{k}: at most {MAX_ITEMS} weights");
    for b in &mut p.boosts {
        ensure!(b.weight > 0.0 && b.weight <= MAX_WEIGHT, "{k}: a site weight ranges from 0 (excluded) to {MAX_WEIGHT}; to remove a site use exclude_sites");
        clean_list(&named("boosts"), &mut b.sites, site)?;
    }
    p.boosts.retain(|b| !b.sites.is_empty());
    let pairs = overrides::parse(&p.weights).map_err(|e| anyhow::anyhow!("{k}: {e}"))?;
    overrides::apply(cfg, &pairs, &cfg.profiles.locked).map_err(|e| anyhow::anyhow!("{k}: {e}"))?;
    p.weights = overrides::describe(&pairs);
    Ok(())
}

/// Checks a whole list: each profile, and that all keys are distinct.
pub fn check_all(list: &mut [Profile], cfg: &Config) -> Result<()> {
    for i in 0..list.len() {
        check(&mut list[i], cfg)?;
        let k = &list[i].key;
        ensure!(!list[..i].iter().any(|o| &o.key == k), "two profiles have the key '{k}'");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiles::SiteBoost;

    fn base() -> Profile {
        Profile { key: " Prova ".into(), name: " Prova ".into(), ..Default::default() }
    }

    #[test]
    fn cleaning() {
        let cfg = Config::default();
        let mut p = base();
        p.sites = vec!["https://www.Esempio.it/pagina".into(), "esempio.it".into(), " ".into()];
        p.langs = vec!["IT".into()];
        p.filetypes = vec![".PDF".into()];
        p.paths = vec!["/blog/".into()];
        p.weights = "search.pagerank_weight=0.2,  rerank.enabled=true".into();
        p.names.insert("en".into(), " Test ".into());
        p.names.insert("??".into(), "x".into());
        check(&mut p, &cfg).unwrap();
        assert_eq!(p.key, "prova");
        assert_eq!(p.sites, vec!["esempio.it"]);
        assert_eq!(p.langs, vec!["it"]);
        assert_eq!(p.filetypes, vec!["pdf"]);
        assert_eq!(p.weights, "search.pagerank_weight=0.2 rerank.enabled=true");
        assert_eq!(p.names.len(), 1);
        assert_eq!(p.names["en"], "Test");
    }

    #[test]
    fn errors() {
        let cfg = Config::default();
        let wrong = |f: &dyn Fn(&mut Profile)| {
            let mut p = base();
            f(&mut p);
            check(&mut p, &cfg).is_err()
        };
        assert!(wrong(&|p| p.key = "con spazio".into()));
        assert!(wrong(&|p| p.key = "-".into()));
        assert!(wrong(&|p| p.name.clear()));
        assert!(wrong(&|p| p.sites = vec!["non un sito".into()]));
        assert!(wrong(&|p| p.langs = vec!["italiano".into()]));
        assert!(wrong(&|p| p.paths = vec!["///".into()]));
        assert!(wrong(&|p| p.boosts = vec![SiteBoost { sites: vec!["a.it".into()], weight: 0.0 }]));
        assert!(wrong(&|p| p.boosts = vec![SiteBoost { sites: vec!["a.it".into()], weight: 11.0 }]));
        assert!(wrong(&|p| p.weights = "crawl.max_pages=3".into()));
        assert!(wrong(&|p| p.weights = "search.results_per_page=50".into()));
        assert!(wrong(&|p| p.sites = vec!["a.it".into(); MAX_ITEMS + 1]));
        let mut two = vec![base(), base()];
        assert!(check_all(&mut two, &cfg).is_err());
    }

    #[test]
    fn url_words() {
        assert_eq!(path_words("/news/Sport/"), vec!["news", "sport"]);
        assert_eq!(path_words("blogspot"), vec!["blogspot"]);
        assert!(path_words("//").is_empty());
    }
}
