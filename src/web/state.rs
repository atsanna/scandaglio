// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! State of the public server: the engine in use, replaceable without a restart.
//! Every 5 seconds it checks the data folder and the configuration: if the
//! index was rebuilt or the semantic vectors (or the quality scores, or the image vectors) updated, it reopens the
//! engine; if the site weights changed, it reloads them; if scandaglio.toml
//! changed (for example from the administration), it applies the new values; the
//! same for the ranking profiles (data/profili.toml).

use crate::index::BUILD_INFO;
use crate::profiles::{Active, Profile};
use crate::search::{Boosts, Engine, Semantic, Visual};
use crate::settings::Settings;
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime};
use tracing::{info, warn};

pub struct AppState {
    engine: RwLock<Arc<Engine>>,
    pub data: PathBuf,
    /// Configuration file to watch (if any).
    config_path: Option<PathBuf>,
    /// HTTP client for the images served by our server.
    pub http: reqwest::Client,
    /// AI answer: per-minute limit and cache (the configuration is in config::current()).
    pub ai_state: super::ai::AiState,
    /// Recent searches.
    pub(crate) cache: super::search_cache::SearchCache,
    /// Searches per minute per IP address.
    pub(crate) limits: super::guard::RateLimit,
    /// «!bang» shortcuts, reloaded with the site weights.
    bangs: RwLock<Arc<std::collections::HashMap<String, crate::bangs::Bang>>>,
    /// Ranking profiles, reloaded when data/profili.toml changes.
    profiles: RwLock<Arc<Vec<Arc<Profile>>>>,
}

/// Modification times of the files the server depends on.
#[derive(PartialEq, Clone, Copy, Default)]
struct Stamps {
    index: Option<SystemTime>,
    vectors: Option<SystemTime>,
    sites: Option<SystemTime>,
    quality: Option<SystemTime>,
    images: Option<SystemTime>,
    config: Option<SystemTime>,
    profiles: Option<SystemTime>,
}

fn modified(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

impl AppState {
    pub fn open(data: &Path, config_path: Option<PathBuf>) -> Result<Arc<Self>> {
        let engine = open_engine(data)?;
        // Thumbnails download images referenced by pages: no internal network (netguard).
        let http = crate::netguard::guard(reqwest::Client::builder())
            .user_agent(crate::crawl::user_agent())
            .redirect(reqwest::redirect::Policy::custom(|a| if a.previous().len() >= 5 || !crate::netguard::url_allowed(a.url()) { a.stop() } else { a.follow() }))
            .build()?;
        Ok(Arc::new(AppState { engine: RwLock::new(Arc::new(engine)), data: data.to_path_buf(), config_path, http, ai_state: Default::default(), cache: Default::default(), limits: Default::default(), bangs: RwLock::new(Arc::new(crate::bangs::map(data))), profiles: RwLock::new(Arc::new(load_profiles(data))) }))
    }

    /// The engine in use right now.
    pub fn engine(&self) -> Arc<Engine> {
        self.engine.read().unwrap().clone()
    }

    /// The «!bang» shortcuts in use, sorted by key (for the help page).
    pub(crate) fn bangs_list(&self) -> Vec<crate::bangs::Bang> {
        let mut v: Vec<_> = self.bangs.read().unwrap().values().cloned().collect();
        v.sort_by(|a, b| a.key.cmp(&b.key));
        v
    }

    /// Destination of a «!bang» shortcut in the query, if there is a known one.
    pub(crate) fn bang_target(&self, q: &str, lang: &str) -> Option<String> {
        if !crate::config::current().search.bangs {
            return None;
        }
        let (key, rest) = crate::bangs::parse(q)?;
        let bangs = self.bangs.read().unwrap().clone();
        bangs.get(&key).map(|b| crate::bangs::target(b, &rest, lang))
    }

    /// The ranking profiles in use (empty if turned off by profiles.enabled).
    pub(crate) fn profiles(&self) -> Arc<Vec<Arc<Profile>>> {
        if !crate::config::current().profiles.enabled {
            return Arc::new(Vec::new());
        }
        self.profiles.read().unwrap().clone()
    }

    /// The profile for a request: `pr` from the address, then the settings,
    /// then profiles.default (profiles::choose); None if none or unknown.
    pub(crate) fn profile_for(&self, pr: Option<&str>, prefs: &super::prefs::Prefs) -> Option<Arc<Active>> {
        let cfg = crate::config::current();
        let key = crate::profiles::choose(pr, prefs.profile.as_deref(), &cfg.profiles.default)?;
        let p = self.profiles().iter().find(|p| p.key == key)?.clone();
        Active::new(p, &cfg).map_err(|e| warn!("profile {key}: {e:#}")).ok().map(Arc::new)
    }

    fn replace(&self, e: Engine) {
        *self.engine.write().unwrap() = Arc::new(e);
        self.cache.clear();
    }

    fn stamps(&self) -> Stamps {
        Stamps {
            index: modified(&self.data.join("index").join(BUILD_INFO)),
            vectors: modified(&self.data.join(crate::semantic::vectors::FILE)),
            sites: modified(&self.data.join(crate::semantic::sites::FILE)),
            quality: modified(&self.data.join(crate::quality::file::FILE)),
            images: modified(&self.data.join(crate::vision::store::FILE)),
            config: self.config_path.as_deref().and_then(modified),
            profiles: modified(&crate::profiles::store::path(&self.data)),
        }
    }
}

fn open_engine(data: &Path) -> Result<Engine> {
    crate::index::ensure_empty(data)?;
    let mut e = Engine::open(&data.join("index"))?;
    let semantic = crate::config::current().semantic.enabled;
    e.set_semantic(semantic.then(|| Semantic::load(data)).flatten());
    e.set_visual(Visual::load(data));
    e.set_boosts(Boosts::load(data)?);
    Ok(e)
}

/// The profiles from the file (or the example ones); with a broken file, none.
fn load_profiles(data: &Path) -> Vec<Arc<Profile>> {
    match crate::profiles::store::load(data) {
        Ok(list) => list.into_iter().map(Arc::new).collect(),
        Err(e) => {
            warn!("ranking profiles not loaded: {e:#}");
            Vec::new()
        }
    }
}

fn settings_version(data: &Path) -> i64 {
    Settings::open_existing(data).ok().flatten().and_then(|s| s.version().ok()).unwrap_or(0)
}

/// Periodic check of index, vectors, weights and configuration.
pub fn spawn_watcher(state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut stamps = state.stamps();
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let st = state.clone();
            match tokio::task::spawn_blocking(move || check(&st, stamps)).await {
                Ok(Ok(s)) => stamps = s,
                Ok(Err(e)) => warn!("index and configuration check: {e}"),
                Err(e) => warn!("index and configuration check interrupted: {e}"),
            }
        }
    });
}

/// Applies the changed configuration file; the paths stay those set at startup.
fn reload_config(state: &AppState) -> Result<bool> {
    let Some(path) = &state.config_path else { return Ok(false) };
    let mut cfg = crate::config::Config::load(path, true)?;
    let old = crate::config::current();
    cfg.data = old.data.clone();
    cfg.crawl.seeds = old.crawl.seeds.clone();
    let semantic_changed = cfg.semantic.enabled != old.semantic.enabled
        || cfg.quality.enabled != old.quality.enabled
        || cfg.quality.per_language_min != old.quality.per_language_min
        || cfg.images.enabled != old.images.enabled
        || cfg.images.model != old.images.model;
    if cfg.server.addr != old.server.addr || cfg.server.tls_cert != old.server.tls_cert || cfg.server.tls_key != old.server.tls_key {
        warn!("server address or certificates changed: they take effect at the next restart");
    }
    crate::config::set_current(cfg);
    state.cache.clear();
    info!("configuration reloaded");
    Ok(semantic_changed)
}

/// Reloads what has changed; returns the new file times.
fn check(state: &AppState, old: Stamps) -> Result<Stamps> {
    let now = state.stamps();
    let mut reopen = false;
    if now.config != old.config {
        match reload_config(state) {
            Ok(semantic_changed) => reopen |= semantic_changed,
            Err(e) => warn!("configuration not reloaded, keeping the previous one: {e:#}"),
        }
    }
    if now.profiles != old.profiles {
        let list = load_profiles(&state.data);
        info!("ranking profiles reloaded: {}", list.len());
        *state.profiles.write().unwrap() = Arc::new(list);
        state.cache.clear();
    }
    reopen |= now.index.is_some() && now.index != old.index;
    reopen |= now.vectors != old.vectors || now.sites != old.sites || now.quality != old.quality || now.images != old.images;
    if reopen {
        let e = open_engine(&state.data)?;
        info!("engine reopened: {} documents", e.stats().docs);
        e.warm_up();
        state.replace(e);
        return Ok(now);
    }
    let engine = state.engine();
    if settings_version(&state.data) != engine.boosts().version {
        let b = Boosts::load(&state.data)?;
        info!("site weights and shortcuts updated (version {})", b.version);
        engine.set_boosts(b);
        *state.bangs.write().unwrap() = Arc::new(crate::bangs::map(&state.data));
        state.cache.clear();
    }
    Ok(now)
}
