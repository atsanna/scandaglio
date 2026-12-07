// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Stato del server pubblico: il motore in uso, sostituibile senza riavvio.
//! Ogni 5 secondi controlla la cartella dei dati e la configurazione: se
//! l'indice è stato ricostruito o i vettori semantici (o i punteggi di qualità, o i vettori delle immagini) aggiornati riapre il
//! motore, se i pesi dei siti sono cambiati li ricarica, se scandaglio.toml è
//! cambiato (per esempio dall'amministrazione) applica i nuovi valori; lo
//! stesso per i profili di ordinamento (data/profili.toml).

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
    /// File di configurazione da tenere d'occhio (se c'è).
    config_path: Option<PathBuf>,
    /// Client HTTP per le immagini servite dal nostro server.
    pub http: reqwest::Client,
    /// Risposta AI: limite al minuto e cache (la configurazione è in config::current()).
    pub ai_state: super::ai::AiState,
    /// Ricerche recenti.
    pub(crate) cache: super::search_cache::SearchCache,
    /// Ricerche al minuto per indirizzo IP.
    pub(crate) limits: super::guard::RateLimit,
    /// Scorciatoie «!bang», ricaricate con i pesi dei siti.
    bangs: RwLock<Arc<std::collections::HashMap<String, crate::bangs::Bang>>>,
    /// Profili di ordinamento, ricaricati quando cambia data/profili.toml.
    profiles: RwLock<Arc<Vec<Arc<Profile>>>>,
}

/// Date di modifica dei file da cui dipende il server.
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
        // Le miniature scaricano immagini indicate dalle pagine: niente rete interna (netguard).
        let http = crate::netguard::guard(reqwest::Client::builder())
            .user_agent(crate::crawl::user_agent())
            .redirect(reqwest::redirect::Policy::custom(|a| if a.previous().len() >= 5 || !crate::netguard::url_allowed(a.url()) { a.stop() } else { a.follow() }))
            .build()?;
        Ok(Arc::new(AppState { engine: RwLock::new(Arc::new(engine)), data: data.to_path_buf(), config_path, http, ai_state: Default::default(), cache: Default::default(), limits: Default::default(), bangs: RwLock::new(Arc::new(crate::bangs::map(data))), profiles: RwLock::new(Arc::new(load_profiles(data))) }))
    }

    /// Il motore in uso adesso.
    pub fn engine(&self) -> Arc<Engine> {
        self.engine.read().unwrap().clone()
    }

    /// Le scorciatoie «!bang» in uso, in ordine di chiave (per la pagina d'aiuto).
    pub(crate) fn bangs_list(&self) -> Vec<crate::bangs::Bang> {
        let mut v: Vec<_> = self.bangs.read().unwrap().values().cloned().collect();
        v.sort_by(|a, b| a.key.cmp(&b.key));
        v
    }

    /// Destinazione di una scorciatoia «!bang» nella ricerca, se ce n'è una nota.
    pub(crate) fn bang_target(&self, q: &str, lang: &str) -> Option<String> {
        if !crate::config::current().search.bangs {
            return None;
        }
        let (key, rest) = crate::bangs::parse(q)?;
        let bangs = self.bangs.read().unwrap().clone();
        bangs.get(&key).map(|b| crate::bangs::target(b, &rest, lang))
    }

    /// I profili di ordinamento in uso (vuoto se spenti da profiles.enabled).
    pub(crate) fn profiles(&self) -> Arc<Vec<Arc<Profile>>> {
        if !crate::config::current().profiles.enabled {
            return Arc::new(Vec::new());
        }
        self.profiles.read().unwrap().clone()
    }

    /// Il profilo per una richiesta: `pr` dell'indirizzo, poi le impostazioni,
    /// poi profiles.default (profiles::choose); None se nessuno o sconosciuto.
    pub(crate) fn profile_for(&self, pr: Option<&str>, prefs: &super::prefs::Prefs) -> Option<Arc<Active>> {
        let cfg = crate::config::current();
        let key = crate::profiles::choose(pr, prefs.profile.as_deref(), &cfg.profiles.default)?;
        let p = self.profiles().iter().find(|p| p.key == key)?.clone();
        Active::new(p, &cfg).map_err(|e| warn!("profilo {key}: {e:#}")).ok().map(Arc::new)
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

/// I profili del file (o quelli di esempio); con un file sbagliato, nessuno.
fn load_profiles(data: &Path) -> Vec<Arc<Profile>> {
    match crate::profiles::store::load(data) {
        Ok(list) => list.into_iter().map(Arc::new).collect(),
        Err(e) => {
            warn!("profili di ordinamento non caricati: {e:#}");
            Vec::new()
        }
    }
}

fn settings_version(data: &Path) -> i64 {
    Settings::open_existing(data).ok().flatten().and_then(|s| s.version().ok()).unwrap_or(0)
}

/// Controllo periodico di indice, vettori, pesi e configurazione.
pub fn spawn_watcher(state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut stamps = state.stamps();
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let st = state.clone();
            match tokio::task::spawn_blocking(move || check(&st, stamps)).await {
                Ok(Ok(s)) => stamps = s,
                Ok(Err(e)) => warn!("controllo di indice e configurazione: {e}"),
                Err(e) => warn!("controllo di indice e configurazione interrotto: {e}"),
            }
        }
    });
}

/// Applica il file di configurazione cambiato; i percorsi restano quelli dell'avvio.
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
        warn!("indirizzo o certificati del server cambiati: valgono dal prossimo riavvio");
    }
    crate::config::set_current(cfg);
    state.cache.clear();
    info!("configurazione ricaricata");
    Ok(semantic_changed)
}

/// Ricarica ciò che è cambiato; restituisce le nuove date dei file.
fn check(state: &AppState, old: Stamps) -> Result<Stamps> {
    let now = state.stamps();
    let mut reopen = false;
    if now.config != old.config {
        match reload_config(state) {
            Ok(semantic_changed) => reopen |= semantic_changed,
            Err(e) => warn!("configurazione non ricaricata, resta la precedente: {e:#}"),
        }
    }
    if now.profiles != old.profiles {
        let list = load_profiles(&state.data);
        info!("profili di ordinamento ricaricati: {}", list.len());
        *state.profiles.write().unwrap() = Arc::new(list);
        state.cache.clear();
    }
    reopen |= now.index.is_some() && now.index != old.index;
    reopen |= now.vectors != old.vectors || now.sites != old.sites || now.quality != old.quality || now.images != old.images;
    if reopen {
        let e = open_engine(&state.data)?;
        info!("motore riaperto: {} documenti", e.stats().docs);
        e.warm_up();
        state.replace(e);
        return Ok(now);
    }
    let engine = state.engine();
    if settings_version(&state.data) != engine.boosts().version {
        let b = Boosts::load(&state.data)?;
        info!("pesi dei siti e scorciatoie aggiornati (versione {})", b.version);
        engine.set_boosts(b);
        *state.bangs.write().unwrap() = Arc::new(crate::bangs::map(&state.data));
        state.cache.clear();
    }
    Ok(now)
}
