// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Configuration file `scandaglio.toml`. Every value can be overridden from
//! the command line; missing ones take the value of the example file embedded
//! in the executable. The configuration in use can be read from anywhere in the
//! program with `current()`; the public server replaces it when the file
//! changes (for example from the administration).

pub mod form;
mod sections;

pub use sections::*;

use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Data folder (crawler store and index).
    pub data: PathBuf,
    pub crawl: CrawlSection,
    pub server: ServerSection,
    pub admin: AdminSection,
    pub refresh: RefreshSection,
    pub index: IndexSection,
    pub search: SearchSection,
    pub semantic: SemanticSection,
    pub rerank: RerankSection,
    pub images: ImagesSection,
    pub eval: EvalSection,
    pub profiles: ProfilesSection,
    pub quality: QualitySection,
    pub import: ImportSection,
    pub kiwix: KiwixSection,
    pub backup: BackupSection,
    pub ui: UiSection,
    pub gpu: GpuSection,
    pub mcp: McpSection,
    pub maps: MapsSection,
    pub schedule: ScheduleSection,
    pub ai: crate::ai::AiConfig,
}

impl Default for Config {
    fn default() -> Self {
        static DEFAULT: OnceLock<Config> = OnceLock::new();
        DEFAULT.get_or_init(|| toml::from_str(TEMPLATE).expect("invalid example configuration file")).clone()
    }
}

static CURRENT: RwLock<Option<Arc<Config>>> = RwLock::new(None);

thread_local! {
    /// Configuration of a single search (ranking profile), valid only on this
    /// thread while the `Scope` that set it is alive.
    static SCOPED: std::cell::RefCell<Option<Arc<Config>>> = const { std::cell::RefCell::new(None) };
}

/// While alive, `current()` on this thread returns the given configuration
/// (for ranking profiles: they change the weights of a single search without
/// touching the one in use for the others). Afterwards the previous one returns.
pub struct Scope(Option<Arc<Config>>);

pub fn scoped(cfg: Arc<Config>) -> Scope {
    Scope(SCOPED.with(|s| s.replace(Some(cfg))))
}

impl Drop for Scope {
    fn drop(&mut self) {
        let prev = self.0.take();
        SCOPED.with(|s| *s.borrow_mut() = prev);
    }
}
static BASE_DIR: OnceLock<PathBuf> = OnceLock::new();

/// The configuration folder, if set.
pub fn base_dir() -> Option<&'static Path> {
    BASE_DIR.get().map(PathBuf::as_path)
}

/// Configuration folder (for .env and lang/); to be set at startup.
pub fn set_base_dir(dir: PathBuf) {
    let _ = BASE_DIR.set(dir);
}

/// Value of a variable from the .env file next to the configuration (NAME=value lines).
pub fn dotenv(name: &str) -> Option<String> {
    let text = std::fs::read_to_string(BASE_DIR.get()?.join(".env")).ok()?;
    text.lines().find_map(|l| {
        let l = l.trim().strip_prefix("export ").unwrap_or(l.trim());
        let (k, v) = l.split_once('=')?;
        (k.trim() == name).then(|| v.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
    })
}

/// The configuration in use (the default one until one is set).
pub fn current() -> Arc<Config> {
    if let Some(c) = SCOPED.with(|s| s.borrow().clone()) {
        return c;
    }
    if let Some(c) = CURRENT.read().unwrap().as_ref() {
        return c.clone();
    }
    let c = Arc::new(Config::default());
    *CURRENT.write().unwrap() = Some(c.clone());
    c
}

pub fn set_current(cfg: Config) {
    *CURRENT.write().unwrap() = Some(Arc::new(cfg));
}

/// Merges the file's values into those of the example file, section by section.
fn merge(base: &mut toml::Table, over: toml::Table) {
    for (k, v) in over {
        match (base.get_mut(&k), v) {
            (Some(toml::Value::Table(b)), toml::Value::Table(o)) => merge(b, o),
            (_, v) => {
                base.insert(k, v);
            }
        }
    }
}

/// Reads a configuration text, filling it in from the example file.
pub fn parse(text: &str) -> Result<Config> {
    let mut base: toml::Table = toml::from_str(TEMPLATE)?;
    merge(&mut base, toml::from_str(text)?);
    let cfg: Config = base.try_into()?;
    cfg.validate()?;
    Ok(cfg)
}

/// Like `parse`, then with some values changed: pairs ("section.key",
/// value written as in TOML; unquoted text counts as a string).
/// The options must exist in the example file (against typos).
pub fn parse_with(text: &str, overrides: &[(String, String)]) -> Result<Config> {
    let mut base: toml::Table = toml::from_str(TEMPLATE)?;
    merge(&mut base, toml::from_str(text)?);
    for (name, raw) in overrides {
        let (section, key) = name.split_once('.').unwrap_or(("", name.as_str()));
        let table = if section.is_empty() { Some(&mut base) } else { base.get_mut(section).and_then(toml::Value::as_table_mut) };
        let table = table.filter(|t| t.contains_key(key)).with_context(|| format!("unknown option: {name}"))?;
        let value = toml::from_str::<toml::Table>(&format!("v = {raw}"))
            .ok()
            .and_then(|mut t| t.remove("v"))
            .unwrap_or_else(|| toml::Value::String(raw.clone()));
        table.insert(key.to_string(), value);
    }
    let cfg: Config = base.try_into()?;
    cfg.validate()?;
    Ok(cfg)
}

/// The example file, embedded in the executable for `scandaglio init`.
pub const TEMPLATE: &str = include_str!("../../scandaglio.toml");
/// The default seeds, embedded in the executable for `scandaglio init`.
pub const SEEDS_TEMPLATE: &str = include_str!("../../seeds.txt");
pub const FILE_NAME: &str = "scandaglio.toml";

/// Folder of the running executable.
pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.canonicalize().ok()?.parent().map(Path::to_path_buf)
}

/// Where to look for the configuration: next to the executable, then in the current folder.
pub fn find() -> Option<PathBuf> {
    [exe_dir().map(|d| d.join(FILE_NAME)), Some(PathBuf::from(FILE_NAME))]
        .into_iter()
        .flatten()
        .find(|p| p.is_file())
}

impl Config {
    /// Relative paths in the file are relative to the folder that contains it.
    pub fn resolve_paths(&mut self, base: &Path) {
        if self.data.is_relative() {
            self.data = base.join(&self.data);
        }
        if self.crawl.seeds.is_relative() {
            self.crawl.seeds = base.join(&self.crawl.seeds);
        }
    }

    /// Reads the file; if it is missing and was not requested explicitly, uses the defaults.
    pub fn load(path: &Path, explicit: bool) -> Result<Self> {
        if !path.exists() {
            if explicit {
                anyhow::bail!("configuration file {} not found", path.display());
            }
            return Ok(Config::default());
        }
        let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        parse(&text).with_context(|| format!("error in {}", path.display()))
    }

    pub fn validate(&self) -> Result<()> {
        let c = &self.crawl;
        anyhow::ensure!(c.max_pages > 0, "crawl.max_pages must be greater than zero");
        anyhow::ensure!(c.max_per_host > 0, "crawl.max_per_host must be greater than zero");
        anyhow::ensure!(c.concurrency > 0, "crawl.concurrency must be greater than zero");
        anyhow::ensure!(c.delay_ms >= 250, "crawl.delay_ms below 250 ms is not polite towards sites");
        anyhow::ensure!(
            c.max_lang_share > 0.0 && c.max_lang_share <= 1.0,
            "crawl.max_lang_share must be between 0 (excluded) and 1"
        );
        anyhow::ensure!(
            crate::text::langid::MODES.contains(&c.lang_model.as_str()),
            "crawl.lang_model must be one of {}",
            crate::text::langid::MODES.join(", ")
        );
        anyhow::ensure!((0.0..=1.0).contains(&c.lang_min_prob), "crawl.lang_min_prob must be between 0 and 1");
        anyhow::ensure!(!c.user_agent.trim().is_empty(), "crawl.user_agent cannot be empty");
        anyhow::ensure!(c.queue_per_host >= c.max_per_host, "crawl.queue_per_host must be at least crawl.max_per_host");
        anyhow::ensure!(self.index.batch_pages >= 100, "index.batch_pages must be at least 100");
        anyhow::ensure!(self.index.memory_mb >= 50, "index.memory_mb must be at least 50");
        anyhow::ensure!(self.search.results_per_page > 0, "search.results_per_page must be greater than zero");
        anyhow::ensure!(self.search.max_results_per_site > 0, "search.max_results_per_site must be greater than zero");
        anyhow::ensure!((0.0..=5.0).contains(&self.search.tracker_weight), "search.tracker_weight must be between 0 and 5");
        anyhow::ensure!((0.0..=3.0).contains(&self.search.quality_weight), "search.quality_weight must be between 0 and 3");
        let qh = self.quality.head.trim();
        anyhow::ensure!(!qh.contains("..") && !qh.starts_with('/'), "quality.head must be a path inside the data folder");
        let tl = c.tracker_list.trim();
        anyhow::ensure!(tl.starts_with("https://") || tl.starts_with("http://"), "crawl.tracker_list must be an http or https URL");
        anyhow::ensure!(self.semantic.fusion_k > 0.0, "semantic.fusion_k must be greater than zero");
        let im = &self.images;
        anyhow::ensure!(im.model.contains('/') && !im.model.contains(".."), "images.model must be a Hugging Face name like \"author/model\"");
        anyhow::ensure!(im.delay_ms >= 250, "images.delay_ms below 250 ms is not polite towards sites");
        anyhow::ensure!(im.concurrency > 0 && im.batch > 0 && im.max_kb > 0 && im.candidates > 0, "images.concurrency, images.batch, images.max_kb and images.candidates must be greater than zero");
        anyhow::ensure!((0.0..=5.0).contains(&im.weight), "images.weight must be between 0 and 5");
        anyhow::ensure!((-30.0..=30.0).contains(&im.min_logit), "images.min_logit must be between -30 and 30");
        let r = &self.rerank;
        anyhow::ensure!((0.0..=1.0).contains(&r.weight), "rerank.weight must be between 0 and 1");
        anyhow::ensure!(r.top_n >= 2, "rerank.top_n must be at least 2");
        anyhow::ensure!((16..=500).contains(&r.passage_tokens), "rerank.passage_tokens must be between 16 and 500");
        anyhow::ensure!(r.max_parallel > 0 && r.batch > 0, "rerank.max_parallel and rerank.batch must be greater than zero");
        let d = self.profiles.default.trim();
        anyhow::ensure!(d.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_'), "profiles.default: invalid profile key");
        anyhow::ensure!(self.eval.keep_runs > 0, "eval.keep_runs must be greater than zero");
        let i = &self.import;
        anyhow::ensure!(i.max_lang_share > 0.0 && i.max_lang_share <= 1.0, "import.max_lang_share must be between 0 (excluded) and 1");
        let s = &self.server;
        anyhow::ensure!(s.tls_cert.is_empty() == s.tls_key.is_empty(), "server.tls_cert and server.tls_key must be set together");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_file_is_valid() {
        let text = include_str!("../../scandaglio.toml");
        let cfg = parse(text).unwrap();
        assert_eq!(format!("{cfg:?}"), format!("{:?}", Config::default()));
        assert_eq!(cfg.crawl.robots_agent(), "ScandaglioBot");
    }

    #[test]
    fn relative_paths() {
        let mut cfg = Config::default();
        cfg.resolve_paths(Path::new("/opt/scandaglio"));
        assert_eq!(cfg.data, PathBuf::from("/opt/scandaglio/data"));
        assert_eq!(cfg.crawl.seeds, PathBuf::from("/opt/scandaglio/seeds.txt"));
        let mut abs = Config { data: "/srv/dati".into(), ..Config::default() };
        abs.resolve_paths(Path::new("/opt/scandaglio"));
        assert_eq!(abs.data, PathBuf::from("/srv/dati"));
    }

    #[test]
    fn partial_values_and_errors() {
        let cfg = parse("[crawl]\nmax_pages = 500").unwrap();
        assert_eq!(cfg.crawl.max_pages, 500);
        assert_eq!(cfg.crawl.delay_ms, 1000);
        assert!(parse("[crawl]\nmax_pagine = 5").is_err());
        assert!(parse("[server]\ntls_cert = \"a.pem\"").is_err());
        let mut bad = Config::default();
        bad.crawl.delay_ms = 10;
        assert!(bad.validate().is_err());
    }

    #[test]
    fn values_changed_on_the_fly() {
        let o = |k: &str, v: &str| (k.to_string(), v.to_string());
        let cfg = parse_with("[rerank]\nweight = 0.2", &[o("rerank.enabled", "true"), o("semantic.fusion_k", "30")]).unwrap();
        assert!(cfg.rerank.enabled);
        assert_eq!(cfg.rerank.weight, 0.2);
        assert_eq!(cfg.semantic.fusion_k, 30.0);
        let cfg = parse_with("", &[o("rerank.model", "BAAI/bge-reranker-base")]).unwrap();
        assert_eq!(cfg.rerank.model, "BAAI/bge-reranker-base");
        assert!(parse_with("", &[o("rerank.pesi", "1")]).is_err());
        assert!(parse_with("", &[o("rerank.weight", "3")]).is_err());
    }

    #[test]
    fn single_search_configuration() {
        let mut c = Config::default();
        c.search.pagerank_weight = 9.0;
        let before = current().search.pagerank_weight;
        {
            let _s = scoped(Arc::new(c));
            assert_eq!(current().search.pagerank_weight, 9.0);
            // On another thread the usual one applies.
            let other = std::thread::spawn(|| current().search.pagerank_weight).join().unwrap();
            assert_eq!(other, before);
        }
        assert_eq!(current().search.pagerank_weight, before);
    }
}
