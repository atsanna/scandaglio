// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Controllo e pulizia di un profilo prima di accettarlo: chiave, siti, lingue,
//! tipi, parole dell'indirizzo, pesi e valori di ordinamento.

use super::{overrides, Profile};
use crate::config::Config;
use anyhow::{bail, ensure, Result};

/// Voci al massimo in ogni elenco (siti, parole…): oltre, la query diventa pesante.
pub const MAX_ITEMS: usize = 300;
/// Peso massimo di un sito (come nella pagina Pesi dei siti).
pub const MAX_WEIGHT: f32 = 10.0;
/// Tipi di pagina riconosciuti dai dati strutturati (index::write, parse::rich).
pub const KINDS: [&str; 4] = ["video", "prodotto", "ricetta", "evento"];
/// Tipi di file dell'indice.
pub const FILETYPES: [&str; 11] = ["html", "pdf", "doc", "docx", "odt", "txt", "rtf", "xls", "xlsx", "ppt", "pptx"];

/// Le parole di un pezzo d'indirizzo ("/news/sport/" → news, sport), come le
/// separa l'indice (tutto ciò che non è lettera o cifra divide).
pub fn path_words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// Una chiave valida: minuscole, cifre, - e _, da 1 a 40 caratteri.
pub fn valid_key(k: &str) -> bool {
    (1..=40).contains(&k.len()) && k != super::NONE && k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn clean_list(name: &str, v: &mut Vec<String>, f: impl Fn(&str) -> Option<String>) -> Result<()> {
    ensure!(v.len() <= MAX_ITEMS, "{name}: al massimo {MAX_ITEMS} voci");
    let mut out: Vec<String> = Vec::with_capacity(v.len());
    for raw in v.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let Some(x) = f(raw) else { bail!("{name}: «{raw}» non valido") };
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

/// Pulisce il profilo (spazi, doppioni, siti scritti come indirizzi) e lo
/// controlla; i valori di ordinamento si provano sulla configurazione `cfg`.
pub fn check(p: &mut Profile, cfg: &Config) -> Result<()> {
    p.key = p.key.trim().to_lowercase();
    p.name = p.name.trim().to_string();
    p.description = p.description.trim().to_string();
    ensure!(valid_key(&p.key), "chiave «{}» non valida: minuscole, cifre, - e _ (al massimo 40)", p.key);
    ensure!(!p.name.is_empty(), "il profilo «{}» non ha un nome", p.key);
    ensure!(p.name.chars().count() <= 60, "nome troppo lungo (al massimo 60 caratteri)");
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
    ensure!(p.max_age_days <= 36_500, "{k}: max_age_days al massimo 36500");
    ensure!(p.boosts.len() <= MAX_ITEMS, "{k}: al massimo {MAX_ITEMS} pesi");
    for b in &mut p.boosts {
        ensure!(b.weight > 0.0 && b.weight <= MAX_WEIGHT, "{k}: il peso di un sito va da 0 (escluso) a {MAX_WEIGHT}; per togliere un sito usa exclude_sites");
        clean_list(&named("boosts"), &mut b.sites, site)?;
    }
    p.boosts.retain(|b| !b.sites.is_empty());
    let pairs = overrides::parse(&p.weights).map_err(|e| anyhow::anyhow!("{k}: {e}"))?;
    overrides::apply(cfg, &pairs, &cfg.profiles.locked).map_err(|e| anyhow::anyhow!("{k}: {e}"))?;
    p.weights = overrides::describe(&pairs);
    Ok(())
}

/// Controlla un elenco intero: ogni profilo e chiavi tutte diverse.
pub fn check_all(list: &mut [Profile], cfg: &Config) -> Result<()> {
    for i in 0..list.len() {
        check(&mut list[i], cfg)?;
        let k = &list[i].key;
        ensure!(!list[..i].iter().any(|o| &o.key == k), "due profili hanno la chiave «{k}»");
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
    fn pulizia() {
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
    fn errori() {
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
    fn parole_dell_indirizzo() {
        assert_eq!(path_words("/news/Sport/"), vec!["news", "sport"]);
        assert_eq!(path_words("blogspot"), vec!["blogspot"]);
        assert!(path_words("//").is_empty());
    }
}
