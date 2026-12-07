// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Web server. No external resources (fonts, scripts, icons): searchers are not
//! tracked by third parties. Preferences live in a cookie, only in the browser.

mod advanced;
mod ai;
mod ai_box;
mod ai_mode;
mod api;
mod cache;
mod cards;
mod enrich;
mod guard;
mod home;
mod info;
mod layout;
pub mod legacy;
pub(crate) use prefs::EFFECTS;
mod maps;
mod params;
mod prefs;
mod profile_menu;
mod report;
mod results;
mod search_cache;
mod license;
mod settings;
mod site;
pub(crate) use site::favicon as favicon_svg;
pub(crate) use layout::BRAND_SVG;
mod similar_sites;
mod state;
pub(crate) mod offline;
mod thumbs;
mod tools;
mod util;
mod verticals;
mod weather;

pub use state::{spawn_watcher, AppState};
pub use util::esc;
pub(crate) use util::enc;
pub(crate) use guard::security_headers;
pub(crate) use util::{fmt_int_l, fmt_signed};

use anyhow::{Context, Result};
use axum::routing::get;
use axum::Router;
use std::net::SocketAddr;
use std::sync::Arc;
use tower_http::compression::predicate::{DefaultPredicate, Predicate};
use tower_http::compression::CompressionLayer;

/// Old (Italian) paths answer with a redirect; anything else is not found.
async fn legacy_redirect(uri: axum::http::Uri) -> axum::response::Response {
    use axum::response::IntoResponse;
    legacy::redirect(legacy::PUBLIC, &uri, "").unwrap_or_else(|| axum::http::StatusCode::NOT_FOUND.into_response())
}

pub async fn serve(state: Arc<AppState>, addr: &str) -> Result<()> {
    offline::set_data(&state.data);
    spawn_watcher(state.clone());
    let warm = state.engine();
    tokio::task::spawn_blocking(move || warm.warm_up());
    let app = Router::new()
        .route("/", get(home::home))
        .route("/favicon.svg", get(site::favicon))
        .route("/favicon.ico", get(site::favicon_ico))
        .route("/robots.txt", get(site::robots))
        .route("/license", get(license::page_license))
        .route("/license.txt", get(license::text))
        .route("/sitemap.xml", get(site::sitemap))
        .route("/search", get(results::search))
        .route("/lucky", get(api::lucky))
        .route("/suggest", get(api::suggest))
        .route("/cache", get(cache::cache))
        .route("/advanced", get(advanced::advanced))
        .route("/advanced/search", get(advanced::advanced_go))
        .route("/settings", get(settings::settings))
        .route("/settings/save", get(settings::settings_save))
        .route("/settings/look", get(settings::look))
        .route("/api/search", get(api::api))
        .route("/stats", get(info::stats))
        .route("/help", get(info::help))
        .route("/img", get(thumbs::image))
        .route("/ai", get(ai::ai_answer).post(ai::ai_follow))
        .route("/ai/vote", axum::routing::post(ai::ai_vote))
        .route("/ai-mode", get(ai_mode::ai_mode))
        .route("/similar-sites", get(similar_sites::similar_sites))
        .route("/report", get(report::report_page).post(report::report_submit))
        .route("/maps", get(maps::maps_page))
        .route("/maps/search", get(maps::maps_search))
        .route("/maps/near", get(maps::maps_near))
        .route("/weather", get(weather::weather))
        .route("/maps/style.json", get(maps::maps_style))
        .route("/maps/tile/{z}/{x}/{y}", get(maps::maps_tile))
        .route("/maps/sat/{z}/{x}/{y}", get(maps::maps_sat))
        .route("/maps/ortho/{z}/{x}/{y}", get(maps::maps_ortho))
        .route("/offline/{pkg}", get(offline::home))
        .route("/offline-search/{pkg}", get(offline::search_in))
        .route("/offline/{pkg}/", get(offline::home))
        .route("/offline/{pkg}/{*path}", get(offline::page))
        .route("/maps/dem/{z}/{x}/{y}", get(maps::maps_dem))
        .route("/maps/lib/{file}", get(maps::maps_lib))
        .route("/maps/font/{stack}/{range}", get(maps::maps_font))
        // Italian addresses of earlier versions: redirected to the English ones.
        .fallback(legacy_redirect)
        .layer(axum::middleware::from_fn_with_state(state.clone(), guard::rate_limit))
        .layer(axum::middleware::from_fn(guard::security_headers))
        .layer(CompressionLayer::new().compress_when(DefaultPredicate::new().and(|_: axum::http::StatusCode, _: axum::http::Version, _: &axum::http::HeaderMap, _: &axum::http::Extensions| {
            crate::config::current().server.compression
        })))
        .with_state(state);
    let service = app.into_make_service_with_connect_info::<SocketAddr>();
    let cfg = crate::config::current();
    let (cert, key) = (&cfg.server.tls_cert, &cfg.server.tls_key);
    if cert.is_empty() {
        let listener = tokio::net::TcpListener::bind(addr).await?;
        tracing::info!("Scandaglio listening on http://{addr}");
        axum::serve(listener, service).await?;
    } else {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let tls = axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key)
            .await
            .with_context(|| format!("certificate {cert} or key {key} not readable"))?;
        let sock: SocketAddr = addr.parse().context("server.addr must be IP:port")?;
        tracing::info!("Scandaglio listening on https://{addr}");
        axum_server::bind_rustls(sock, tls).serve(service).await?;
    }
    Ok(())
}

