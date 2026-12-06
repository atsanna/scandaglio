//! «Leggi offline»: le voci dei pacchetti Kiwix lette dai file ZIM tenuti dopo
//! l'import (kiwix.keep_files), all'indirizzo /offline/<pacchetto>/<voce>, con
//! il loro stile e i link interni (relativi) che restano dentro il file. Niente
//! risorse esterne: chi legge non contatta Wikipedia né altri siti.

use super::AppState;
use axum::extract::{Path as UrlPath, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Pacchetto da cui leggere: nome e file ZIM.
#[derive(Clone)]
struct Pack {
    name: String,
    file: PathBuf,
}

/// Sito (it.wikipedia.org) → pacchetto, dallo stato dei pacchetti importati.
static BY_HOST: Mutex<Option<(SystemTime, HashMap<String, Pack>)>> = Mutex::new(None);
/// File ZIM aperti.
static OPEN: Mutex<Option<HashMap<PathBuf, Arc<zim::Zim>>>> = Mutex::new(None);

fn packs(data: &Path) -> HashMap<String, Pack> {
    let state = crate::kiwix::State::path(data);
    let mtime = std::fs::metadata(&state).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    let mut g = BY_HOST.lock().unwrap_or_else(|e| e.into_inner());
    if g.as_ref().is_none_or(|(t, _)| *t != mtime) {
        let dir = crate::kiwix::dir(data);
        let map = crate::kiwix::State::load(data)
            .packages
            .into_iter()
            .filter(|(_, s)| !s.source.is_empty())
            .map(|(name, s)| (s.source.clone(), Pack { name, file: dir.join(&s.file) }))
            .collect();
        *g = Some((mtime, map));
    }
    g.as_ref().map(|(_, m)| m.clone()).unwrap_or_default()
}

/// Cartella dei dati del server (per i link nei risultati, che non la ricevono).
static DATA: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn set_data(data: &Path) {
    let _ = DATA.set(data.to_path_buf());
}

/// Il link «Leggi offline» di una pagina, se viene da un pacchetto il cui file c'è ancora.
pub fn link(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    let path = u.path().strip_prefix("/wiki/")?;
    let p = packs(DATA.get()?).get(u.host_str()?)?.clone();
    p.file.exists().then(|| format!("/offline/{}/{path}", p.name))
}

fn open(file: &Path) -> Option<Arc<zim::Zim>> {
    let mut g = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    if let Some(z) = map.get(file) {
        return Some(z.clone());
    }
    let z = Arc::new(zim::Zim::new(file).ok()?);
    map.insert(file.to_path_buf(), z.clone());
    Some(z)
}

enum Found {
    Page(String, Vec<u8>),
    Moved(String),
}

fn lookup(z: &zim::Zim, path: &str) -> Option<Found> {
    let entry = if path.is_empty() { z.main_page().ok()?? } else { z.get_by_path(zim::Namespace::UserContent, path).ok()?? };
    if path.is_empty() || matches!(entry.target, Some(zim::Target::Redirect(_))) {
        // Rinvii e pagina principale: si va all'indirizzo vero, così i link relativi funzionano.
        let target = z.resolve(entry).ok()?;
        return Some(Found::Moved(target.url));
    }
    let mime = match &entry.mime_type {
        zim::MimeType::Type(t) => t.clone(),
        _ => "application/octet-stream".into(),
    };
    let bytes = z.entry_content(&entry).ok()??.to_vec().ok()?;
    Some(Found::Page(mime, bytes))
}

/// Percorso con i caratteri speciali codificati (le «/» restano).
fn encode_path(p: &str) -> String {
    let mut out = String::with_capacity(p.len());
    for b in p.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~!$&'()*,;=:@/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(crate) async fn page(State(app): State<Arc<AppState>>, UrlPath((name, path)): UrlPath<(String, String)>) -> Response {
    serve(app, name, path).await
}

pub(crate) async fn home(State(app): State<Arc<AppState>>, UrlPath(name): UrlPath<String>) -> Response {
    serve(app, name, String::new()).await
}

async fn serve(app: Arc<AppState>, name: String, path: String) -> Response {
    let Some(p) = packs(&app.data).into_values().find(|p| p.name == name) else { return StatusCode::NOT_FOUND.into_response() };
    let found = tokio::task::spawn_blocking(move || open(&p.file).and_then(|z| lookup(&z, &path))).await.ok().flatten();
    match found {
        Some(Found::Moved(to)) => Redirect::to(&format!("/offline/{name}/{}", encode_path(&to))).into_response(),
        Some(Found::Page(mime, bytes)) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "public, max-age=86400".into()),
                // Solo ciò che sta nel file: nessuna richiesta verso altri siti.
                (header::CONTENT_SECURITY_POLICY, "default-src 'self' 'unsafe-inline' data:; connect-src 'self'; frame-ancestors 'self'".into()),
            ],
            bytes,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
