//! Server web. Nessuna risorsa esterna (font, script, icone): chi cerca non
//! viene tracciato da terzi. Le preferenze stanno in un cookie, solo sul browser.

mod advanced;
mod api;
mod cache;
mod home;
mod info;
mod layout;
mod params;
mod prefs;
mod results;
mod settings;
mod tools;
mod util;

pub use util::esc;

use crate::search::Engine;
use anyhow::Result;
use axum::routing::get;
use axum::Router;
use std::sync::Arc;

pub async fn serve(engine: Arc<Engine>, addr: &str) -> Result<()> {
    let app = Router::new()
        .route("/", get(home::home))
        .route("/search", get(results::search))
        .route("/fortunato", get(api::lucky))
        .route("/suggest", get(api::suggest))
        .route("/cache", get(cache::cache))
        .route("/avanzata", get(advanced::advanced))
        .route("/avanzata/cerca", get(advanced::advanced_go))
        .route("/impostazioni", get(settings::settings))
        .route("/impostazioni/salva", get(settings::settings_save))
        .route("/api/search", get(api::api))
        .route("/stats", get(info::stats))
        .route("/aiuto", get(info::help))
        .with_state(engine);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("Scandaglio in ascolto su http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
