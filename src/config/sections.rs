// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Le sezioni di `scandaglio.toml`. I valori predefiniti non stanno qui ma
//! nel file di esempio stesso (TEMPLATE): un'unica fonte, che è anche ciò che
//! la pagina Configurazione dell'amministrazione mostra e modifica.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct CrawlSection {
    /// Scarica anche indirizzi della rete interna (netguard): spento di serie.
    pub allow_private_hosts: bool,
    pub seeds: PathBuf,
    pub max_pages: usize,
    pub max_per_host: usize,
    pub concurrency: usize,
    pub delay_ms: u64,
    pub max_depth: u32,
    pub max_lang_share: f64,
    pub favor_langs: Vec<String>,
    pub suggest: Vec<String>,
    pub user_agent: String,
    pub timeout_secs: u64,
    pub max_crawl_delay_secs: u64,
    pub max_page_kb: usize,
    pub max_document_kb: usize,
    pub documents: bool,
    pub max_text_chars: usize,
    pub min_text_chars: usize,
    pub max_links_per_page: usize,
    pub max_images_per_page: usize,
    pub lang_quota_warmup: usize,
    pub sitemap_max_urls: usize,
    pub sitemap_max_files: usize,
    pub queue_per_host: usize,
    pub max_frontier: usize,
    pub prefer_recent: bool,
    pub max_age_days: u64,
    pub renew_full_sites: bool,
    pub renew_min_gap_days: u64,
    pub renew_per_host: usize,
    pub suggested_feeds: bool,
    pub feed_paths: Vec<String>,
    pub feed_max_per_site: usize,
    pub feed_max_items: usize,
    pub count_trackers: bool,
    pub tracker_list: String,
    pub lang_model: String,
    pub lang_min_prob: f64,
}

impl CrawlSection {
    /// Nome del crawler per robots.txt: la prima parola dello User-Agent, senza versione.
    pub fn robots_agent(&self) -> &str {
        self.user_agent.split(['/', ' ']).next().unwrap_or("ScandaglioBot")
    }
}

/// Aggiornamento e pulizia (scandaglio aggiorna).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct RefreshSection {
    pub older_than_days: u64,
    pub max_pages: usize,
    pub failures_before_removal: i64,
    pub failure_spacing_hours: i64,
    pub site_failures_before_removal: i64,
    pub max_feeds: usize,
}

/// Costruzione dell'indice (scandaglio index).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct IndexSection {
    pub memory_mb: usize,
    pub threads: usize,
    pub batch_pages: usize,
    pub pagerank_iterations: usize,
    pub near_duplicates: bool,
}

/// Ordinamento e presentazione dei risultati. Serialize serve ai profili di
/// ordinamento, che ne cambiano i valori per una sola ricerca.
#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct SearchSection {
    pub results_per_page: usize,
    pub max_results_per_site: usize,
    pub max_candidates: usize,
    pub news_days: i64,
    pub max_images: usize,
    pub weight_title: f32,
    pub weight_anchor: f32,
    pub weight_headings: f32,
    pub weight_url: f32,
    pub weight_description: f32,
    pub weight_body: f32,
    pub pagerank_weight: f32,
    pub depth_penalty: f32,
    pub pref_lang_boost: f32,
    pub news_freshness_boost: f32,
    pub news_freshness_days: f32,
    pub freshness_all_tabs: bool,
    pub collapse_translations: bool,
    pub bangs: bool,
    pub tracker_weight: f32,
    pub quality_weight: f32,
}

/// Ricerca semantica (serve il modello: scandaglio modello).
#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct SemanticSection {
    pub enabled: bool,
    pub batch: usize,
    pub passage_tokens: usize,
    pub threads: usize,
    pub low_priority: bool,
    pub recall_min: f32,
    pub recall_max: usize,
    pub fusion_k: f32,
    pub similar_min_pages: usize,
}

/// Immagini cercate per contenuto (serve il modello: scandaglio modello immagini;
/// i vettori: scandaglio immagini).
#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct ImagesSection {
    pub enabled: bool,
    /// Nome del modello su Hugging Face (famiglia SigLIP).
    pub model: String,
    pub max_per_run: usize,
    pub max_kb: usize,
    pub min_side: u32,
    pub concurrency: usize,
    pub delay_ms: u64,
    pub batch: usize,
    pub retry_days: u64,
    pub min_logit: f32,
    pub candidates: usize,
    pub weight: f32,
}

/// Classificatore di qualità dei testi: punteggi dai vettori semantici.
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct QualitySection {
    pub enabled: bool,
    /// File di una testa diversa da quella inclusa (relativo alla cartella dei dati); vuoto = inclusa.
    pub head: String,
    /// Pagine col punteggio perché una lingua abbia la sua pagina tipica; 0 = una sola per tutte.
    pub per_language_min: usize,
}

/// Reranker: un cross-encoder rilegge domanda e pagina per i primi risultati
/// (serve il modello: scandaglio modello reranker).
#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct RerankSection {
    pub enabled: bool,
    /// Nome del modello su Hugging Face.
    pub model: String,
    pub top_n: usize,
    pub passage_tokens: usize,
    pub batch: usize,
    /// Peso del giudizio del modello rispetto all'ordine di prima (da 0 a 1).
    pub weight: f32,
    pub budget_ms: u64,
    pub max_parallel: usize,
}

/// Valutazione dell'ordinamento (scandaglio valuta).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct EvalSection {
    /// Configurazioni da confrontare: "nome: sezione.chiave=valore …".
    pub variants: Vec<String>,
    pub keep_runs: usize,
}

/// Profili di ordinamento (data/profili.toml, pagina Profili dell'amministrazione).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct ProfilesSection {
    pub enabled: bool,
    /// Profilo di chi non ne sceglie uno (chiave; vuoto = nessuno).
    pub default: String,
    /// Opzioni "sezione.chiave" che un profilo non può cambiare.
    pub locked: Vec<String>,
}

/// Import da Common Crawl (scandaglio importa).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct ImportSection {
    pub collection: String,
    pub max_files: usize,
    pub min_text_chars: usize,
    pub max_lang_share: f64,
    pub keep_files: bool,
}

/// Backup e ripristino (scandaglio backup, scandaglio ripristina).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct BackupSection {
    pub dir: String,
    pub keep: usize,
    pub full: bool,
}

/// Contenuti di Kiwix (scandaglio kiwix): Wikipedia e gli altri progetti Wikimedia in file ZIM.
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct KiwixSection {
    pub packages: Vec<String>,
    pub catalog: String,
    pub min_text_chars: usize,
    pub keep_files: bool,
    /// Modalità offline: si cerca solo nelle pagine dei pacchetti e i link aprono la copia offline.
    pub offline_mode: bool,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct ServerSection {
    pub addr: String,
    pub tls_cert: String,
    pub tls_key: String,
    pub cache_entries: usize,
    pub cache_secs: u64,
    pub requests_per_minute: u32,
    pub trust_proxy: bool,
    pub compression: bool,
    pub reports_per_hour: i64,
    pub image_max_kb: usize,
    pub thumbs_cache_mb: u64,
    /// Dove si scarica il codice sorgente di questa installazione (AGPL, sezione 13).
    pub source_url: String,
}

/// Scheda grafica per i modelli (vettori semantici).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct GpuSection {
    /// "auto", "gpu" o "cpu".
    pub mode: String,
    pub device: u32,
    pub min_free_mb: u64,
}

/// Mappe in locale (scandaglio mappe).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct MapsSection {
    pub enabled: bool,
    pub packages: Vec<String>,
    pub satellite: bool,
    pub terrain: bool,
    pub terrain_max_zoom: u8,
    pub tilt_3d: u8,
    pub shadow_3d: u8,
    pub update_check: bool,
    pub update_days: u32,
    pub max_pitch: u8,
    pub addresses: bool,
    pub weather: bool,
    pub max_zoom: u8,
    pub world_max_zoom: u8,
    pub planet: String,
}

/// Pianificazione dei lavori nell'amministrazione.
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct ScheduleSection {
    pub timezone: String,
    pub crawl_at: String,
    pub crawl_days: Vec<String>,
    pub refresh_at: String,
    pub refresh_days: Vec<String>,
    pub vectors_at: String,
    pub vectors_days: Vec<String>,
    pub images_at: String,
    pub images_days: Vec<String>,
    pub quality_at: String,
    pub quality_days: Vec<String>,
    pub maps_at: String,
    pub maps_days: Vec<String>,
    pub lists_at: String,
    pub lists_days: Vec<String>,
    pub backup_at: String,
    pub backup_days: Vec<String>,
}

/// Server MCP (scandaglio mcp).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct McpSection {
    pub allow_admin: bool,
    pub page_chars: usize,
}

/// Lingua delle interfacce.
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct UiSection {
    pub lang: String,
    pub follow_browser: bool,
    /// Effetto della home per chi non ne ha scelto uno: chart, wave, particles, queries, none.
    pub home_effect: String,
    /// Nota di chi gestisce l'installazione, in fondo alla home: una riga per
    /// lingua («it: …», «en: …»), una riga senza prefisso per tutte le altre.
    pub home_notice: Vec<String>,
    /// Riga del copyright nel piè di pagina («© 2026 …»); vuota = nessuna.
    pub copyright: String,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct AdminSection {
    pub addr: String,
    /// Permette un indirizzo non locale (sconsigliato: l'amministrazione non ha password).
    pub allow_remote: bool,
    pub auto_crawl_suggestions: bool,
    pub base_path: String,
    pub public_url: String,
    pub disk_dirs: Vec<String>,
    /// Ore di validità di una sessione dopo l'accesso con la password.
    pub session_hours: u64,
}

/// `Default` di ogni sezione: quella del file di esempio.
macro_rules! from_template {
    ($($t:ty => $f:ident),* $(,)?) => {$(
        impl Default for $t {
            fn default() -> Self {
                super::Config::default().$f
            }
        }
    )*};
}

from_template!(
    CrawlSection => crawl,
    RefreshSection => refresh,
    IndexSection => index,
    SearchSection => search,
    SemanticSection => semantic,
    ImagesSection => images,
    RerankSection => rerank,
    EvalSection => eval,
    ProfilesSection => profiles,
    QualitySection => quality,
    ImportSection => import,
    KiwixSection => kiwix,
    BackupSection => backup,
    ServerSection => server,
    UiSection => ui,
    GpuSection => gpu,
    McpSection => mcp,
    MapsSection => maps,
    ScheduleSection => schedule,
    AdminSection => admin,
    crate::ai::AiConfig => ai,
);
