// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! File di configurazione `scandaglio.toml`. Ogni valore può essere
//! sovrascritto dalla riga di comando; quelli assenti prendono il valore del
//! file di esempio incluso nell'eseguibile. La configurazione in uso è
//! leggibile da ogni parte del programma con `current()`; il server pubblico
//! la sostituisce quando il file cambia (per esempio dall'amministrazione).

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
    /// Cartella dei dati (archivio del crawler e indice).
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
        DEFAULT.get_or_init(|| toml::from_str(TEMPLATE).expect("file di configurazione di esempio non valido")).clone()
    }
}

static CURRENT: RwLock<Option<Arc<Config>>> = RwLock::new(None);

thread_local! {
    /// Configurazione di una sola ricerca (profilo di ordinamento), valida solo
    /// su questo thread finché vive la `Scope` che l'ha impostata.
    static SCOPED: std::cell::RefCell<Option<Arc<Config>>> = const { std::cell::RefCell::new(None) };
}

/// Finché vive, `current()` su questo thread restituisce la configurazione data
/// (per i profili di ordinamento: cambiano i pesi di una sola ricerca, senza
/// toccare quella in uso per le altre). Alla fine torna quella di prima.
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

/// La cartella della configurazione, se impostata.
pub fn base_dir() -> Option<&'static Path> {
    BASE_DIR.get().map(PathBuf::as_path)
}

/// Cartella della configurazione (per .env e lang/); da impostare all'avvio.
pub fn set_base_dir(dir: PathBuf) {
    let _ = BASE_DIR.set(dir);
}

/// Valore di una variabile dal file .env accanto alla configurazione (righe NOME=valore).
pub fn dotenv(name: &str) -> Option<String> {
    let text = std::fs::read_to_string(BASE_DIR.get()?.join(".env")).ok()?;
    text.lines().find_map(|l| {
        let l = l.trim().strip_prefix("export ").unwrap_or(l.trim());
        let (k, v) = l.split_once('=')?;
        (k.trim() == name).then(|| v.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
    })
}

/// La configurazione in uso (quella predefinita finché non se ne imposta una).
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

/// Unisce i valori del file a quelli del file di esempio, sezione per sezione.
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

/// Legge un testo di configurazione completandolo con il file di esempio.
pub fn parse(text: &str) -> Result<Config> {
    let mut base: toml::Table = toml::from_str(TEMPLATE)?;
    merge(&mut base, toml::from_str(text)?);
    let cfg: Config = base.try_into()?;
    cfg.validate()?;
    Ok(cfg)
}

/// Come `parse`, poi con alcuni valori cambiati: coppie ("sezione.chiave",
/// valore scritto come in TOML; un testo senza virgolette vale come stringa).
/// Le opzioni devono esistere nel file di esempio (contro gli errori di battitura).
pub fn parse_with(text: &str, overrides: &[(String, String)]) -> Result<Config> {
    let mut base: toml::Table = toml::from_str(TEMPLATE)?;
    merge(&mut base, toml::from_str(text)?);
    for (name, raw) in overrides {
        let (section, key) = name.split_once('.').unwrap_or(("", name.as_str()));
        let table = if section.is_empty() { Some(&mut base) } else { base.get_mut(section).and_then(toml::Value::as_table_mut) };
        let table = table.filter(|t| t.contains_key(key)).with_context(|| format!("opzione sconosciuta: {name}"))?;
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

/// Il file di esempio, incluso nell'eseguibile per `scandaglio init`.
pub const TEMPLATE: &str = include_str!("../../scandaglio.toml");
/// I semi predefiniti, inclusi nell'eseguibile per `scandaglio init`.
pub const SEEDS_TEMPLATE: &str = include_str!("../../seeds.txt");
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
        parse(&text).with_context(|| format!("errore in {}", path.display()))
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
        anyhow::ensure!(
            crate::text::langid::MODES.contains(&c.lang_model.as_str()),
            "crawl.lang_model va scelto fra {}",
            crate::text::langid::MODES.join(", ")
        );
        anyhow::ensure!((0.0..=1.0).contains(&c.lang_min_prob), "crawl.lang_min_prob va fra 0 e 1");
        anyhow::ensure!(!c.user_agent.trim().is_empty(), "crawl.user_agent non può essere vuoto");
        anyhow::ensure!(c.queue_per_host >= c.max_per_host, "crawl.queue_per_host deve essere almeno crawl.max_per_host");
        anyhow::ensure!(self.index.batch_pages >= 100, "index.batch_pages deve essere almeno 100");
        anyhow::ensure!(self.index.memory_mb >= 50, "index.memory_mb deve essere almeno 50");
        anyhow::ensure!(self.search.results_per_page > 0, "search.results_per_page deve essere maggiore di zero");
        anyhow::ensure!(self.search.max_results_per_site > 0, "search.max_results_per_site deve essere maggiore di zero");
        anyhow::ensure!((0.0..=5.0).contains(&self.search.tracker_weight), "search.tracker_weight va fra 0 e 5");
        anyhow::ensure!((0.0..=3.0).contains(&self.search.quality_weight), "search.quality_weight va fra 0 e 3");
        let qh = self.quality.head.trim();
        anyhow::ensure!(!qh.contains("..") && !qh.starts_with('/'), "quality.head deve essere un percorso dentro la cartella dei dati");
        let tl = c.tracker_list.trim();
        anyhow::ensure!(tl.starts_with("https://") || tl.starts_with("http://"), "crawl.tracker_list deve essere un indirizzo http o https");
        anyhow::ensure!(self.semantic.fusion_k > 0.0, "semantic.fusion_k deve essere maggiore di zero");
        let im = &self.images;
        anyhow::ensure!(im.model.contains('/') && !im.model.contains(".."), "images.model deve essere un nome Hugging Face come «autore/modello»");
        anyhow::ensure!(im.delay_ms >= 250, "images.delay_ms sotto 250 ms non è educato verso i siti");
        anyhow::ensure!(im.concurrency > 0 && im.batch > 0 && im.max_kb > 0 && im.candidates > 0, "images.concurrency, images.batch, images.max_kb e images.candidates devono essere maggiori di zero");
        anyhow::ensure!((0.0..=5.0).contains(&im.weight), "images.weight va fra 0 e 5");
        anyhow::ensure!((-30.0..=30.0).contains(&im.min_logit), "images.min_logit va fra -30 e 30");
        let r = &self.rerank;
        anyhow::ensure!((0.0..=1.0).contains(&r.weight), "rerank.weight va fra 0 e 1");
        anyhow::ensure!(r.top_n >= 2, "rerank.top_n deve essere almeno 2");
        anyhow::ensure!((16..=500).contains(&r.passage_tokens), "rerank.passage_tokens va fra 16 e 500");
        anyhow::ensure!(r.max_parallel > 0 && r.batch > 0, "rerank.max_parallel e rerank.batch devono essere maggiori di zero");
        let d = self.profiles.default.trim();
        anyhow::ensure!(d.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_'), "profiles.default: chiave di profilo non valida");
        anyhow::ensure!(self.eval.keep_runs > 0, "eval.keep_runs deve essere maggiore di zero");
        let i = &self.import;
        anyhow::ensure!(i.max_lang_share > 0.0 && i.max_lang_share <= 1.0, "import.max_lang_share va fra 0 (escluso) e 1");
        let s = &self.server;
        anyhow::ensure!(s.tls_cert.is_empty() == s.tls_key.is_empty(), "server.tls_cert e server.tls_key vanno indicati insieme");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn il_file_di_esempio_e_valido() {
        let text = include_str!("../../scandaglio.toml");
        let cfg = parse(text).unwrap();
        assert_eq!(format!("{cfg:?}"), format!("{:?}", Config::default()));
        assert_eq!(cfg.crawl.robots_agent(), "ScandaglioBot");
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
    fn valori_cambiati_al_volo() {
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
    fn configurazione_di_una_sola_ricerca() {
        let mut c = Config::default();
        c.search.pagerank_weight = 9.0;
        let before = current().search.pagerank_weight;
        {
            let _s = scoped(Arc::new(c));
            assert_eq!(current().search.pagerank_weight, 9.0);
            // Su un altro thread vale quella di sempre.
            let other = std::thread::spawn(|| current().search.pagerank_weight).join().unwrap();
            assert_eq!(other, before);
        }
        assert_eq!(current().search.pagerank_weight, before);
    }
}
