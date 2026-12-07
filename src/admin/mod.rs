// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Administration service, separate from the public server: index data,
//! crawler statistics, site weights, suggestions, starting jobs.
//! It listens only on local addresses (unless `admin.allow_remote`) and talks to
//! the public server only through the files in the data folder.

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

/// Data the administration receives at startup.
pub struct Context {
    pub data: PathBuf,
    pub config: Option<PathBuf>,
    /// Address of the public server, for links to pages.
    pub server_addr: String,
}

pub struct AdminState {
    pub ctx: Context,
    /// Token against requests forged by other sites open in the browser.
    pub token: String,
    engine: Mutex<Option<(Option<SystemTime>, Arc<Engine>)>>,
    pub jobs: Mutex<jobs::Jobs>,
    /// Archive counts refreshed in the background.
    pub stats: stats_cache::StatsCache,
    /// Sessions opened with the password, and failed attempts.
    pub sessions: auth::Sessions,
}

impl AdminState {
    /// Address of the public site for links: admin.public_url or http://server.addr.
    pub fn public_url(&self) -> String {
        let u = crate::config::current().admin.public_url.trim().trim_end_matches('/').to_string();
        if u.is_empty() { format!("http://{}", self.ctx.server_addr) } else { u }
    }

    /// The engine on the current index, reopened if the index was rebuilt.
    pub fn engine(&self) -> Option<Arc<Engine>> {
        let dir = self.ctx.data.join("index");
        // Reopened when the index, the vectors (similar pages and sites) or the quality scores change.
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

    /// The configuration file to show and edit (created next to the executable if missing).
    pub fn config_file(&self) -> PathBuf {
        self.ctx.config.clone().unwrap_or_else(|| crate::config::exe_dir().unwrap_or_else(|| PathBuf::from(".")).join(crate::config::FILE_NAME))
    }

    /// Reloads the configuration after a change; the paths stay those of startup.
    pub fn reload_config(&self) {
        match crate::config::Config::load(&self.config_file(), true) {
            Ok(mut cfg) => {
                let old = crate::config::current();
                cfg.data = old.data.clone();
                cfg.crawl.seeds = old.crawl.seeds.clone();
                crate::config::set_current(cfg);
            }
            Err(e) => tracing::warn!("configuration not reloaded: {e:#}"),
        }
    }

    pub fn crawl_db(&self) -> PathBuf {
        self.ctx.data.join("crawl.db")
    }
}

/// Random token from /dev/urandom (with a fallback if it is not available).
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
    let sock: SocketAddr = addr.parse().context("admin.addr must be IP:port, for example 127.0.0.1:8078")?;
    if !sock.ip().is_loopback() && !allow_remote {
        anyhow::bail!(
            "the administration has no password and must not be exposed: {addr} is not a local address. \
             Use 127.0.0.1, or set admin.allow_remote = true if you know what you are doing"
        );
    }
    if !sock.ip().is_loopback() {
        tracing::warn!("administration on a non-local address ({addr}): anyone who can reach it can change it");
    }
    Ok(())
}

/// Old (Italian) administration paths answer with a redirect; anything else is not found.
/// The prefix middleware adds the base path to the redirect.
async fn legacy(uri: axum::http::Uri) -> axum::response::Response {
    use axum::response::IntoResponse;
    crate::web::legacy::redirect(crate::web::legacy::ADMIN, &uri, "").unwrap_or_else(|| axum::http::StatusCode::NOT_FOUND.into_response())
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
        .route("/sites", get(sites::list))
        .route("/site", get(sites::detail))
        .route("/site/refetch", post(refetch::refetch))
        .route("/weights", get(boosts::page).post(boosts::save))
        .route("/weights/delete", post(boosts::delete))
        .route("/suggestions", get(suggestions::page).post(suggestions::add))
        .route("/suggestions/status", post(suggestions::set_status))
        .route("/cleanup", get(cleanup::page).post(cleanup::act))
        .route("/bangs", get(bangs_page::page).post(bangs_page::save))
        .route("/bangs/delete", post(bangs_page::delete))
        .route("/profiles", get(profiles::page).post(profiles::save))
        .route("/profiles/delete", post(profiles::delete))
        .route("/profiles/evaluate", post(profiles::evaluate))
        .route("/evaluation", get(assess::page))
        .route("/evaluation/start", post(assess::start))
        .route("/evaluation/save", post(assess::save))
        .route("/evaluation/delete", post(assess::delete))
        .route("/config", get(configuration::page).post(configuration::save))
        .route("/jobs", get(jobs::page))
        .route("/jobs/start", post(jobs::start))
        .route("/jobs/stop", post(jobs::stop))
        .route("/jobs/maps", post(maps_card::save))
        .route("/jobs/kiwix", post(kiwix_card::save))
        .route("/jobs/kiwix/offline", post(kiwix_card::offline))
        .route("/jobs/backup", post(backup_card::now))
        .route("/jobs/backup/verify", post(backup_card::verify))
        .route("/jobs/backup/restore", post(backup_card::restore))
        .route("/jobs/kiwix/catalog", post(kiwix_card::load_catalog))
        .route("/jobs/schedule", post(schedule_card::save))
        .route("/lang", get(ui::set_lang))
        .route("/login", get(auth::login_page).post(auth::login))
        .route("/logout", post(auth::logout))
        // Italian addresses of earlier versions: redirected to the English ones.
        .fallback(legacy)
        // Password (if set) before every page; locked if reachable from outside without one.
        .layer(axum::middleware::from_fn_with_state(state.clone(), auth::guard))
        // Like the public site: no framing by others, no external resources, no Referer;
        // and administration pages do not stay in the browser cache.
        .layer(axum::middleware::from_fn(crate::web::security_headers))
        .layer(axum::middleware::from_fn(no_store))
        .with_state(state.clone());
    let base = base_path();
    let app = if base.is_empty() {
        app
    } else {
        tracing::info!("administration under the prefix {base}");
        // "/admin/" (with the slash) redirects to "/admin", the home page.
        let home = base.clone();
        Router::new()
            .route(&format!("{base}/"), get(move || async move { axum::response::Redirect::permanent(&home) }))
            .nest(&base, app)
            .layer(axum::middleware::from_fn(prefix::links))
    };
    // Checks the jobs every 2 seconds: end, outcome, index after the crawl.
    stats_cache::spawn(state.clone());
    state.jobs.lock().unwrap().resume_suggestions(&state.ctx);
    let poll = state.clone();
    tokio::spawn(async move {
        // Every 30 seconds also the scheduled jobs ([schedule]).
        for i in 0u64.. {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            poll.jobs.lock().unwrap().poll(&poll.ctx);
            if i % 15 == 0 {
                schedule::tick(&poll);
            }
        }
    });
    // Once a day: are there newer maps? (notice on the Overview)
    let upd = state.ctx.data.clone();
    tokio::spawn(async move {
        loop {
            crate::maps::updates::refresh_if_old(&upd).await;
            // Today's Kiwix catalog, if in use (for new versions of the chosen packages).
            if crate::kiwix::Catalog::load(&upd).is_some() {
                let _ = crate::kiwix::Catalog::fresh(&upd, &crate::config::current().kiwix.catalog).await;
            }
            tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        }
    });
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("administration listening on http://{addr} (do not expose it externally)");
    if auth::stored(&state.ctx.data).is_none() {
        if allow_remote {
            tracing::warn!("administration reachable from outside without a password: it only shows how to set one (scandaglio password)");
        } else {
            tracing::warn!("administration without a password: to set one, run scandaglio password");
        }
    }
    // The client's address is needed to limit failed login attempts.
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await?;
    Ok(())
}

/// Administration pages never cached (they contain configuration and tokens).
async fn no_store(req: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    let mut r = next.run(req).await;
    r.headers_mut().entry(axum::http::header::CACHE_CONTROL).or_insert(axum::http::HeaderValue::from_static("no-store"));
    // "same-origin" instead of the public site's "no-referrer": with no-referrer
    // browsers send `Origin: null` on form posts, and the same-origin check of the
    // forms (and of the login) would refuse every change. No Referer still leaves
    // for other sites.
    r.headers_mut().insert(axum::http::header::REFERRER_POLICY, axum::http::HeaderValue::from_static("same-origin"));
    r
}

/// Path prefix (admin.base_path), normalized: "" or "/admin".
pub fn base_path() -> String {
    let b = crate::config::current().admin.base_path.trim().trim_matches('/').to_string();
    if b.is_empty() { b } else { format!("/{b}") }
}

/// Sum of the sizes of the files in a folder.
pub fn dir_size(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|it| it.flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_addresses_only() {
        assert!(check_local("127.0.0.1:8078", false).is_ok());
        assert!(check_local("[::1]:8078", false).is_ok());
        assert!(check_local("0.0.0.0:8078", false).is_err());
        assert!(check_local("192.168.1.5:8078", false).is_err());
        assert!(check_local("192.168.1.5:8078", true).is_ok());
    }
}
