// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Server web. Nessuna risorsa esterna (font, script, icone): chi cerca non
//! viene tracciato da terzi. Le preferenze stanno in un cookie, solo sul browser.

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
        .route("/licenza", get(license::page_license))
        .route("/licenza.txt", get(license::text))
        .route("/sitemap.xml", get(site::sitemap))
        .route("/search", get(results::search))
        .route("/fortunato", get(api::lucky))
        .route("/suggest", get(api::suggest))
        .route("/cache", get(cache::cache))
        .route("/avanzata", get(advanced::advanced))
        .route("/avanzata/cerca", get(advanced::advanced_go))
        .route("/impostazioni", get(settings::settings))
        .route("/impostazioni/salva", get(settings::settings_save))
        .route("/impostazioni/aspetto", get(settings::look))
        .route("/api/search", get(api::api))
        .route("/stats", get(info::stats))
        .route("/aiuto", get(info::help))
        .route("/img", get(thumbs::image))
        .route("/ai", get(ai::ai_answer).post(ai::ai_follow))
        .route("/ai/voto", axum::routing::post(ai::ai_vote))
        .route("/modalita-ai", get(ai_mode::ai_mode))
        .route("/siti-simili", get(similar_sites::similar_sites))
        .route("/segnala", get(report::report_page).post(report::report_submit))
        .route("/mappe", get(maps::maps_page))
        .route("/mappe/cerca", get(maps::maps_search))
        .route("/mappe/vicino", get(maps::maps_near))
        .route("/meteo", get(weather::weather))
        .route("/mappe/stile.json", get(maps::maps_style))
        .route("/mappe/tile/{z}/{x}/{y}", get(maps::maps_tile))
        .route("/mappe/sat/{z}/{x}/{y}", get(maps::maps_sat))
        .route("/mappe/orto/{z}/{x}/{y}", get(maps::maps_ortho))
        .route("/offline/{pkg}", get(offline::home))
        .route("/offline-cerca/{pkg}", get(offline::search_in))
        .route("/offline/{pkg}/", get(offline::home))
        .route("/offline/{pkg}/{*path}", get(offline::page))
        .route("/mappe/dem/{z}/{x}/{y}", get(maps::maps_dem))
        .route("/mappe/lib/{file}", get(maps::maps_lib))
        .route("/mappe/font/{stack}/{range}", get(maps::maps_font))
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
        tracing::info!("Scandaglio in ascolto su http://{addr}");
        axum::serve(listener, service).await?;
    } else {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let tls = axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key)
            .await
            .with_context(|| format!("certificato {cert} o chiave {key} non leggibili"))?;
        let sock: SocketAddr = addr.parse().context("server.addr deve essere IP:porta")?;
        tracing::info!("Scandaglio in ascolto su https://{addr}");
        axum_server::bind_rustls(sock, tls).serve(service).await?;
    }
    Ok(())
}

