//! Stato del server pubblico: il motore in uso, sostituibile senza riavvio.
//! Ogni 5 secondi controlla la cartella dei dati: se l'indice è stato
//! ricostruito lo riapre, se i pesi dei siti sono cambiati li ricarica.

use crate::index::BUILD_INFO;
use crate::search::{Boosts, Engine};
use crate::settings::Settings;
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime};
use tracing::{info, warn};

pub struct AppState {
    engine: RwLock<Arc<Engine>>,
    pub data: PathBuf,
}

impl AppState {
    pub fn open(data: &Path) -> Result<Arc<Self>> {
        let engine = Engine::open(&data.join("index"))?;
        engine.set_boosts(Boosts::load(data)?);
        Ok(Arc::new(AppState { engine: RwLock::new(Arc::new(engine)), data: data.to_path_buf() }))
    }

    /// Il motore in uso adesso.
    pub fn engine(&self) -> Arc<Engine> {
        self.engine.read().unwrap().clone()
    }

    fn replace(&self, e: Engine) {
        *self.engine.write().unwrap() = Arc::new(e);
    }
}

fn build_stamp(data: &Path) -> Option<SystemTime> {
    std::fs::metadata(data.join("index").join(BUILD_INFO)).and_then(|m| m.modified()).ok()
}

fn settings_version(data: &Path) -> i64 {
    Settings::open_existing(data).ok().flatten().and_then(|s| s.version().ok()).unwrap_or(0)
}

/// Controllo periodico di indice e pesi.
pub fn spawn_watcher(state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut stamp = build_stamp(&state.data);
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let st = state.clone();
            match tokio::task::spawn_blocking(move || check(&st, stamp)).await {
                Ok(Ok(s)) => stamp = s,
                Ok(Err(e)) => warn!("controllo di indice e pesi: {e}"),
                Err(e) => warn!("controllo di indice e pesi interrotto: {e}"),
            }
        }
    });
}

/// Ricarica ciò che è cambiato; restituisce il nuovo contrassegno dell'indice.
fn check(state: &AppState, stamp: Option<SystemTime>) -> Result<Option<SystemTime>> {
    let now = build_stamp(&state.data);
    if now.is_some() && now != stamp {
        let e = Engine::open(&state.data.join("index"))?;
        e.set_boosts(Boosts::load(&state.data)?);
        info!("indice ricostruito: caricati {} documenti", e.stats().docs);
        state.replace(e);
        return Ok(now);
    }
    let engine = state.engine();
    if settings_version(&state.data) != engine.boosts().version {
        let b = Boosts::load(&state.data)?;
        info!("pesi dei siti aggiornati (versione {})", b.version);
        engine.set_boosts(b);
    }
    Ok(stamp)
}
