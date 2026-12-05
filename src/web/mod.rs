//! Server web. Nessuna risorsa esterna (font, script, icone): chi cerca non
//! viene tracciato da terzi. Le preferenze stanno in un cookie, solo sul browser.

mod advanced;
mod ai;
mod api;
mod cache;
mod cards;
mod enrich;
mod home;
mod info;
mod layout;
mod params;
mod prefs;
mod report;
mod results;
mod settings;
mod state;
mod thumbs;
mod tools;
mod util;
mod verticals;

pub use state::{spawn_watcher, AppState};
pub use util::esc;
pub(crate) use util::{fmt_int, fmt_signed};

use anyhow::Result;
use axum::routing::get;
use axum::Router;
use std::sync::Arc;

pub async fn serve(state: Arc<AppState>, addr: &str) -> Result<()> {
    spawn_watcher(state.clone());
    let warm = state.engine();
    tokio::task::spawn_blocking(move || warm.warm_up());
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
        .route("/img", get(thumbs::image))
        .route("/ai", get(ai::ai_answer))
        .route("/segnala", get(report::report_page).post(report::report_submit))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("Scandaglio in ascolto su http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
