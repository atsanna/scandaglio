// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Servizio di amministrazione, separato dal server pubblico: dati dell'indice,
//! statistiche del crawler, pesi dei siti, segnalazioni, avvio dei lavori.
//! Ascolta solo su indirizzi locali (salvo `admin.allow_remote`) e comunica col
//! server pubblico solo attraverso i file nella cartella dei dati.

mod ai_votes;
pub mod auth;
mod assess;
mod bangs_page;
mod boosts;
mod choices;
mod cleanup;
mod configuration;
mod data;
mod disk;
mod gpu_card;
mod format;
mod jobs;
mod layout;
mod backup_card;
mod kiwix_card;
mod maps_card;
mod overview;
mod profiles;
mod refetch;
mod sites;
mod stats_cache;
mod prefix;
mod quality_card;
mod schedule;
mod schedule_card;
mod suggestions;
mod trackers_card;
mod ui;

use crate::index::BUILD_INFO;
use crate::search::{Boosts, Engine, Semantic};
use anyhow::{Context as _, Result};
use axum::routing::{get, post};
use axum::Router;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Dati che l'amministrazione riceve all'avvio.
pub struct Context {
    pub data: PathBuf,
    pub config: Option<PathBuf>,
    /// Indirizzo del server pubblico, per i link alle pagine.
    pub server_addr: String,
}

pub struct AdminState {
    pub ctx: Context,
    /// Gettone contro le richieste falsificate da altri siti aperti nel browser.
    pub token: String,
    engine: Mutex<Option<(Option<SystemTime>, Arc<Engine>)>>,
    pub jobs: Mutex<jobs::Jobs>,
    /// Conteggi dell'archivio rifatti in background.
    pub stats: stats_cache::StatsCache,
    /// Sessioni aperte con la password e tentativi sbagliati.
    pub sessions: auth::Sessions,
}

impl AdminState {
    /// Indirizzo del sito pubblico per i link: admin.public_url o http://server.addr.
    pub fn public_url(&self) -> String {
        let u = crate::config::current().admin.public_url.trim().trim_end_matches('/').to_string();
        if u.is_empty() { format!("http://{}", self.ctx.server_addr) } else { u }
    }

    /// Il motore sull'indice attuale, riaperto se l'indice è stato ricostruito.
    pub fn engine(&self) -> Option<Arc<Engine>> {
        let dir = self.ctx.data.join("index");
        // Si riapre quando cambiano l'indice, i vettori (pagine e siti simili) o i punteggi di qualità.
        let modified = |p: PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let stamp = [
            dir.join(BUILD_INFO),
            self.ctx.data.join(crate::semantic::vectors::FILE),
            self.ctx.data.join(crate::semantic::sites::FILE),
            self.ctx.data.join(crate::quality::file::FILE),
        ]
            .into_iter()
            .filter_map(modified)
            .max();
        let mut slot = self.engine.lock().unwrap();
        if let Some((s, e)) = slot.as_ref() {
            if *s == stamp {
                e.set_boosts(Boosts::load(&self.ctx.data).unwrap_or_default());
                return Some(e.clone());
            }
        }
        let mut engine = Engine::open(&dir).ok()?;
        engine.set_semantic(Semantic::load(&self.ctx.data));
        let e = Arc::new(engine);
        e.set_boosts(Boosts::load(&self.ctx.data).unwrap_or_default());
        *slot = Some((stamp, e.clone()));
        Some(e)
    }

    /// Il file di configurazione da mostrare e modificare (creato accanto all'eseguibile se manca).
    pub fn config_file(&self) -> PathBuf {
        self.ctx.config.clone().unwrap_or_else(|| crate::config::exe_dir().unwrap_or_else(|| PathBuf::from(".")).join(crate::config::FILE_NAME))
    }

    /// Rilegge la configurazione dopo una modifica; i percorsi restano quelli dell'avvio.
    pub fn reload_config(&self) {
        match crate::config::Config::load(&self.config_file(), true) {
            Ok(mut cfg) => {
                let old = crate::config::current();
                cfg.data = old.data.clone();
                cfg.crawl.seeds = old.crawl.seeds.clone();
                crate::config::set_current(cfg);
            }
            Err(e) => tracing::warn!("configurazione non ricaricata: {e:#}"),
        }
    }

    pub fn crawl_db(&self) -> PathBuf {
        self.ctx.data.join("crawl.db")
    }
}

/// Gettone casuale da /dev/urandom (con un ripiego se non è disponibile).
fn make_token() -> String {
    use std::io::Read;
    let mut buf = [0u8; 16];
    let ok = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut buf)).is_ok();
    if !ok {
        let seed = format!("{:?}{}", SystemTime::now(), std::process::id());
        buf[..8].copy_from_slice(&crate::text::fnv64(&seed).to_le_bytes());
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

fn check_local(addr: &str, allow_remote: bool) -> Result<()> {
    let sock: SocketAddr = addr.parse().context("admin.addr deve essere IP:porta, per esempio 127.0.0.1:8078")?;
    if !sock.ip().is_loopback() && !allow_remote {
        anyhow::bail!(
            "l'amministrazione non ha password e non va esposta: {addr} non è un indirizzo locale. \
             Usa 127.0.0.1, oppure imposta admin.allow_remote = true se sai cosa fai"
        );
    }
    if !sock.ip().is_loopback() {
        tracing::warn!("amministrazione su un indirizzo non locale ({addr}): chiunque la raggiunga può modificarla");
    }
    Ok(())
}

pub async fn serve(ctx: Context, addr: &str, allow_remote: bool) -> Result<()> {
    check_local(addr, allow_remote)?;
    std::fs::create_dir_all(&ctx.data)?;
    let state: Arc<AdminState> = Arc::new(AdminState {
        ctx,
        token: make_token(),
        engine: Mutex::new(None),
        jobs: Mutex::new(jobs::Jobs::default()),
        stats: Default::default(),
        sessions: Default::default(),
    });
    let app = Router::new()
        .route("/", get(overview::page))
        .route("/favicon.svg", get(crate::web::favicon_svg))
        .route("/siti", get(sites::list))
        .route("/sito", get(sites::detail))
        .route("/sito/riscarica", post(refetch::refetch))
        .route("/pesi", get(boosts::page).post(boosts::save))
        .route("/pesi/elimina", post(boosts::delete))
        .route("/segnalazioni", get(suggestions::page).post(suggestions::add))
        .route("/segnalazioni/stato", post(suggestions::set_status))
        .route("/pulizia", get(cleanup::page).post(cleanup::act))
        .route("/scorciatoie", get(bangs_page::page).post(bangs_page::save))
        .route("/scorciatoie/elimina", post(bangs_page::delete))
        .route("/profili", get(profiles::page).post(profiles::save))
        .route("/profili/elimina", post(profiles::delete))
        .route("/profili/valuta", post(profiles::evaluate))
        .route("/valutazione", get(assess::page))
        .route("/valutazione/avvia", post(assess::start))
        .route("/valutazione/salva", post(assess::save))
        .route("/valutazione/elimina", post(assess::delete))
        .route("/configurazione", get(configuration::page).post(configuration::save))
        .route("/lavori", get(jobs::page))
        .route("/lavori/avvia", post(jobs::start))
        .route("/lavori/ferma", post(jobs::stop))
        .route("/lavori/mappe", post(maps_card::save))
        .route("/lavori/kiwix", post(kiwix_card::save))
        .route("/lavori/kiwix/offline", post(kiwix_card::offline))
        .route("/lavori/backup", post(backup_card::now))
        .route("/lavori/backup/verifica", post(backup_card::verify))
        .route("/lavori/backup/ripristina", post(backup_card::restore))
        .route("/lavori/kiwix/catalogo", post(kiwix_card::load_catalog))
        .route("/lavori/pianificazione", post(schedule_card::save))
        .route("/lingua", get(ui::set_lang))
        .route("/accesso", get(auth::login_page).post(auth::login))
        .route("/esci", post(auth::logout))
        // Password (se impostata) prima di ogni pagina; blocco se raggiungibile da fuori senza.
        .layer(axum::middleware::from_fn_with_state(state.clone(), auth::guard))
        // Come il sito pubblico: niente cornici altrui, niente risorse esterne, niente Referer;
        // e le pagine dell'amministrazione non restano nella cache del browser.
        .layer(axum::middleware::from_fn(crate::web::security_headers))
        .layer(axum::middleware::from_fn(no_store))
        .with_state(state.clone());
    let base = base_path();
    let app = if base.is_empty() {
        app
    } else {
        tracing::info!("amministrazione sotto il prefisso {base}");
        // "/admin/" (con la barra) rinvia a "/admin", la pagina principale.
        let home = base.clone();
        Router::new()
            .route(&format!("{base}/"), get(move || async move { axum::response::Redirect::permanent(&home) }))
            .nest(&base, app)
            .layer(axum::middleware::from_fn(prefix::links))
    };
    // Controlla i lavori ogni 2 secondi: fine, esito, indice dopo il crawl.
    stats_cache::spawn(state.clone());
    state.jobs.lock().unwrap().resume_suggestions(&state.ctx);
    let poll = state.clone();
    tokio::spawn(async move {
        // Ogni 30 secondi anche i lavori pianificati ([schedule]).
        for i in 0u64.. {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            poll.jobs.lock().unwrap().poll(&poll.ctx);
            if i % 15 == 0 {
                schedule::tick(&poll);
            }
        }
    });
    // Una volta al giorno: ci sono mappe più recenti? (avviso nella Panoramica)
    let upd = state.ctx.data.clone();
    tokio::spawn(async move {
        loop {
            crate::maps::updates::refresh_if_old(&upd).await;
            // Catalogo di Kiwix di oggi, se lo si usa (per le versioni nuove dei pacchetti scelti).
            if crate::kiwix::Catalog::load(&upd).is_some() {
                let _ = crate::kiwix::Catalog::fresh(&upd, &crate::config::current().kiwix.catalog).await;
            }
            tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        }
    });
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("amministrazione in ascolto su http://{addr} (non esporla all'esterno)");
    if auth::stored(&state.ctx.data).is_none() {
        if allow_remote {
            tracing::warn!("amministrazione raggiungibile da fuori senza password: mostra solo come impostarla (scandaglio password)");
        } else {
            tracing::warn!("amministrazione senza password: per impostarla, scandaglio password");
        }
    }
    // L'indirizzo di chi si collega serve a limitare i tentativi di accesso sbagliati.
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await?;
    Ok(())
}

/// Pagine dell'amministrazione mai in cache (contengono configurazione e gettoni).
async fn no_store(req: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    let mut r = next.run(req).await;
    r.headers_mut().entry(axum::http::header::CACHE_CONTROL).or_insert(axum::http::HeaderValue::from_static("no-store"));
    r
}

/// Prefisso dei percorsi (admin.base_path), normalizzato: "" oppure "/admin".
pub fn base_path() -> String {
    let b = crate::config::current().admin.base_path.trim().trim_matches('/').to_string();
    if b.is_empty() { b } else { format!("/{b}") }
}

/// Somma delle dimensioni dei file di una cartella.
pub fn dir_size(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|it| it.flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_indirizzi_locali() {
        assert!(check_local("127.0.0.1:8078", false).is_ok());
        assert!(check_local("[::1]:8078", false).is_ok());
        assert!(check_local("0.0.0.0:8078", false).is_err());
        assert!(check_local("192.168.1.5:8078", false).is_err());
        assert!(check_local("192.168.1.5:8078", true).is_ok());
    }
}
