// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! The sections of `scandaglio.toml`. The default values do not live here but
//! in the example file itself (TEMPLATE): a single source, which is also what
//! the Configuration page of the administration shows and edits.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct CrawlSection {
    /// Also fetch addresses on the internal network (netguard): off by default.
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
    pub robots_cache_hours: u64,
    pub sitemap_every_days: u64,
    pub unreachable_retries: u32,
    pub max_pages_per_run: usize,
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
    /// Crawler name for robots.txt: the first word of the User-Agent, without version.
    pub fn robots_agent(&self) -> &str {
        self.user_agent.split(['/', ' ']).next().unwrap_or("ScandaglioBot")
    }
}

/// Refresh and cleanup (scandaglio refresh).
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

/// Index building (scandaglio index).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct IndexSection {
    pub memory_mb: usize,
    pub threads: usize,
    pub batch_pages: usize,
    pub pagerank_iterations: usize,
    pub near_duplicates: bool,
}

/// Ranking and presentation of results. Serialize is needed by ranking
/// profiles, which change its values for a single search.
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

/// Semantic search (needs the model: scandaglio model).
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

/// Images searched by content (needs the model: scandaglio model images;
/// the vectors: scandaglio images).
#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct ImagesSection {
    pub enabled: bool,
    /// Model name on Hugging Face (SigLIP family).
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

/// Text quality classifier: scores from the semantic vectors.
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct QualitySection {
    pub enabled: bool,
    /// File of a head other than the built-in one (relative to the data folder); empty = built-in.
    pub head: String,
    /// Scored pages needed for a language to get its own typical page; 0 = one for all.
    pub per_language_min: usize,
}

/// Reranker: a cross-encoder rereads query and page for the top results
/// (needs the model: scandaglio model reranker).
#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct RerankSection {
    pub enabled: bool,
    /// Model name on Hugging Face.
    pub model: String,
    pub top_n: usize,
    pub passage_tokens: usize,
    pub batch: usize,
    /// Weight of the model's judgement relative to the previous order (0 to 1).
    pub weight: f32,
    pub budget_ms: u64,
    pub max_parallel: usize,
}

/// Ranking evaluation (scandaglio evaluate).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct EvalSection {
    /// Configurations to compare: "name: section.key=value …".
    pub variants: Vec<String>,
    pub keep_runs: usize,
}

/// Ranking profiles (data/profili.toml, Profiles page of the administration).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct ProfilesSection {
    pub enabled: bool,
    /// Profile for those who do not choose one (key; empty = none).
    pub default: String,
    /// "section.key" options that a profile cannot change.
    pub locked: Vec<String>,
}

/// Import from Common Crawl (scandaglio import).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct ImportSection {
    pub collection: String,
    pub max_files: usize,
    pub min_text_chars: usize,
    pub max_lang_share: f64,
    pub keep_files: bool,
}

/// Backup and restore (scandaglio backup, scandaglio restore).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct BackupSection {
    pub dir: String,
    pub keep: usize,
    pub full: bool,
}

/// Kiwix content (scandaglio kiwix): Wikipedia and the other Wikimedia projects in ZIM files.
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct KiwixSection {
    pub packages: Vec<String>,
    pub catalog: String,
    pub min_text_chars: usize,
    pub keep_files: bool,
    /// Offline mode: search only the pages of the packages, and links open the offline copy.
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
    /// Where the source code of this installation can be downloaded (AGPL, section 13).
    pub source_url: String,
}

/// Graphics card for the models (semantic vectors).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct GpuSection {
    /// "auto", "gpu" or "cpu".
    pub mode: String,
    pub device: u32,
    pub min_free_mb: u64,
}

/// Local maps (scandaglio maps).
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

/// Job scheduling in the administration.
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

/// MCP server (scandaglio mcp).
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct McpSection {
    pub allow_admin: bool,
    pub page_chars: usize,
}

/// Interface language.
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct UiSection {
    pub lang: String,
    pub follow_browser: bool,
    /// Home page effect for those who have not chosen one: chart, wave, particles, queries, none.
    pub home_effect: String,
    /// Note from whoever runs the installation, at the bottom of the home page: one
    /// line per language ("it: …", "en: …"), one line without prefix for all the others.
    pub home_notice: Vec<String>,
    /// Copyright line in the footer ("© 2026 …"); empty = none.
    pub copyright: String,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct AdminSection {
    pub addr: String,
    /// Allows a non-local address (not recommended: set a password first with `scandaglio password`).
    pub allow_remote: bool,
    pub auto_crawl_suggestions: bool,
    pub base_path: String,
    pub public_url: String,
    pub disk_dirs: Vec<String>,
    /// Hours a session stays valid after logging in with the password.
    pub session_hours: u64,
    pub one_job_at_a_time: bool,
}

/// `Default` of each section: the one from the example file.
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
