//! File di configurazione `scandaglio.toml`. Ogni valore può essere
//! sovrascritto dalla riga di comando; quelli assenti prendono il predefinito.

use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Deserialize, Debug, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Cartella dei dati (archivio del crawler e indice).
    pub data: PathBuf,
    pub crawl: CrawlSection,
    pub server: ServerSection,
    pub admin: AdminSection,
    pub refresh: RefreshSection,
    pub semantic: SemanticSection,
    pub ai: crate::ai::AiConfig,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct CrawlSection {
    pub seeds: PathBuf,
    pub max_pages: usize,
    pub max_per_host: usize,
    pub concurrency: usize,
    pub delay_ms: u64,
    pub max_depth: u32,
    pub max_lang_share: f64,
    pub favor_langs: Vec<String>,
    pub suggest: Vec<String>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct ServerSection {
    pub addr: String,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct AdminSection {
    pub addr: String,
    /// Permette un indirizzo non locale (sconsigliato: l'amministrazione non ha password).
    pub allow_remote: bool,
}

/// Ricerca semantica (serve il modello: scandaglio modello).
#[derive(Deserialize, Debug, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct SemanticSection {
    pub enabled: bool,
}

impl Default for SemanticSection {
    fn default() -> Self {
        SemanticSection { enabled: true }
    }
}

/// Aggiornamento e pulizia (scandaglio aggiorna).
#[derive(Deserialize, Debug, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct RefreshSection {
    pub older_than_days: u64,
    pub max_pages: usize,
    pub failures_before_removal: i64,
    pub failure_spacing_hours: i64,
    pub site_failures_before_removal: i64,
    pub max_feeds: usize,
}

impl Default for RefreshSection {
    fn default() -> Self {
        RefreshSection {
            older_than_days: 7,
            max_pages: 2000,
            failures_before_removal: 3,
            failure_spacing_hours: 24,
            site_failures_before_removal: 3,
            max_feeds: 50,
        }
    }
}

impl Default for AdminSection {
    fn default() -> Self {
        AdminSection { addr: "127.0.0.1:8078".into(), allow_remote: false }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config { data: "data".into(), crawl: CrawlSection::default(), server: ServerSection::default(), admin: AdminSection::default(), refresh: RefreshSection::default(), semantic: SemanticSection::default(), ai: crate::ai::AiConfig::default() }
    }
}

impl Default for CrawlSection {
    fn default() -> Self {
        CrawlSection {
            seeds: "seeds.txt".into(),
            max_pages: 10_000,
            max_per_host: 200,
            concurrency: 48,
            delay_ms: 1000,
            max_depth: 6,
            max_lang_share: 0.35,
            favor_langs: Vec::new(),
            suggest: Vec::new(),
        }
    }
}

impl Default for ServerSection {
    fn default() -> Self {
        ServerSection { addr: "127.0.0.1:8077".into() }
    }
}

/// Il file di esempio, incluso nell'eseguibile per `scandaglio init`.
pub const TEMPLATE: &str = include_str!("../scandaglio.toml");
/// I semi predefiniti, inclusi nell'eseguibile per `scandaglio init`.
pub const SEEDS_TEMPLATE: &str = include_str!("../seeds.txt");
pub const FILE_NAME: &str = "scandaglio.toml";

/// Cartella dell'eseguibile in uso.
pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.canonicalize().ok()?.parent().map(Path::to_path_buf)
}

/// Dove cercare la configurazione: accanto all'eseguibile, poi nella cartella corrente.
pub fn find() -> Option<PathBuf> {
    [exe_dir().map(|d| d.join(FILE_NAME)), Some(PathBuf::from(FILE_NAME))]
        .into_iter()
        .flatten()
        .find(|p| p.is_file())
}

impl Config {
    /// I percorsi relativi del file valgono rispetto alla cartella che lo contiene.
    pub fn resolve_paths(&mut self, base: &Path) {
        if self.data.is_relative() {
            self.data = base.join(&self.data);
        }
        if self.crawl.seeds.is_relative() {
            self.crawl.seeds = base.join(&self.crawl.seeds);
        }
    }

    /// Legge il file; se manca e non è stato chiesto esplicitamente, usa i predefiniti.
    pub fn load(path: &Path, explicit: bool) -> Result<Self> {
        if !path.exists() {
            if explicit {
                anyhow::bail!("file di configurazione {} non trovato", path.display());
            }
            return Ok(Config::default());
        }
        let text = std::fs::read_to_string(path).with_context(|| format!("lettura di {}", path.display()))?;
        let cfg: Config = toml::from_str(&text).with_context(|| format!("errore in {}", path.display()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<()> {
        let c = &self.crawl;
        anyhow::ensure!(c.max_pages > 0, "crawl.max_pages deve essere maggiore di zero");
        anyhow::ensure!(c.max_per_host > 0, "crawl.max_per_host deve essere maggiore di zero");
        anyhow::ensure!(c.concurrency > 0, "crawl.concurrency deve essere maggiore di zero");
        anyhow::ensure!(c.delay_ms >= 250, "crawl.delay_ms sotto 250 ms non è educato verso i siti");
        anyhow::ensure!(
            c.max_lang_share > 0.0 && c.max_lang_share <= 1.0,
            "crawl.max_lang_share va fra 0 (escluso) e 1"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn il_file_di_esempio_e_valido() {
        let text = include_str!("../scandaglio.toml");
        let cfg: Config = toml::from_str(text).unwrap();
        cfg.validate().unwrap();
        let d = Config::default();
        assert_eq!(cfg.crawl.max_pages, d.crawl.max_pages);
        assert_eq!(cfg.crawl.max_lang_share, d.crawl.max_lang_share);
        assert_eq!(cfg.server.addr, d.server.addr);
    }

    #[test]
    fn percorsi_relativi() {
        let mut cfg = Config::default();
        cfg.resolve_paths(Path::new("/opt/scandaglio"));
        assert_eq!(cfg.data, PathBuf::from("/opt/scandaglio/data"));
        assert_eq!(cfg.crawl.seeds, PathBuf::from("/opt/scandaglio/seeds.txt"));
        let mut abs = Config { data: "/srv/dati".into(), ..Config::default() };
        abs.resolve_paths(Path::new("/opt/scandaglio"));
        assert_eq!(abs.data, PathBuf::from("/srv/dati"));
    }

    #[test]
    fn valori_parziali_e_errori() {
        let cfg: Config = toml::from_str("[crawl]\nmax_pages = 500").unwrap();
        assert_eq!(cfg.crawl.max_pages, 500);
        assert_eq!(cfg.crawl.delay_ms, 1000);
        assert!(toml::from_str::<Config>("[crawl]\nmax_pagine = 5").is_err());
        let mut bad = Config::default();
        bad.crawl.delay_ms = 10;
        assert!(bad.validate().is_err());
    }
}
