// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Immagini servite dal nostro server, così chi cerca non viene contattato dai
//! siti d'origine. Si scaricano solo immagini presenti nell'indice (mai un
//! indirizzo arbitrario), si rifiutano gli SVG (possono contenere script) e se
//! ne tiene una copia in data/thumbs/, entro server.thumbs_cache_mb (le più
//! vecchie si cancellano).

use super::state::AppState;
use axum::extract::{Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Copie scritte dall'ultimo controllo dello spazio.
static WRITES: AtomicU32 = AtomicU32::new(0);

/// Tiene la cartella delle copie entro il limite, togliendo le più vecchie.
fn prune(dir: &Path, max_bytes: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(std::time::SystemTime, u64, std::path::PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= max_bytes {
        return;
    }
    files.sort();
    for (_, len, path) in files {
        if total <= max_bytes * 9 / 10 {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct ImgParams {
    d: u64,
    k: String,
}

fn valid_key(k: &str) -> bool {
    k == "og" || k == "v" || (k.len() <= 2 && k.chars().all(|c| c.is_ascii_digit()))
}

fn image_type(ct: &str) -> Option<&'static str> {
    let ct = ct.to_ascii_lowercase();
    ["image/jpeg", "image/png", "image/webp", "image/gif", "image/avif"].into_iter().find(|t| ct.starts_with(t))
}

fn reply(bytes: Vec<u8>, ct: &str) -> Response {
    (
        [
            (header::CONTENT_TYPE, ct.to_string()),
            (header::CACHE_CONTROL, "public, max-age=604800".into()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'".into()),
        ],
        bytes,
    )
        .into_response()
}

async fn fetch(client: &reqwest::Client, url: &str) -> Option<(Vec<u8>, &'static str)> {
    // Niente indirizzi della rete interna scritti come numero (i nomi li controlla la risoluzione).
    if !url::Url::parse(url).is_ok_and(|u| crate::netguard::url_allowed(&u)) {
        return None;
    }
    let mut resp = client.get(url).timeout(Duration::from_secs(10)).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let ct = image_type(resp.headers().get(header::CONTENT_TYPE)?.to_str().ok()?)?;
    let mut body = Vec::new();
    let max = crate::config::current().server.image_max_kb * 1024;
    while let Some(chunk) = resp.chunk().await.ok()? {
        body.extend_from_slice(&chunk);
        if body.len() > max {
            return None;
        }
    }
    Some((body, ct))
}

pub(crate) async fn image(State(app): State<Arc<AppState>>, Query(p): Query<ImgParams>) -> Response {
    if !valid_key(&p.k) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let dir = app.data.join("thumbs");
    let name = format!("{:016x}", crate::text::fnv64(&format!("{}-{}", p.d, p.k)));
    let (bin, kind) = (dir.join(format!("{name}.bin")), dir.join(format!("{name}.type")));
    if let (Ok(bytes), Ok(ct)) = (std::fs::read(&bin), std::fs::read_to_string(&kind)) {
        return reply(bytes, ct.trim());
    }
    let e = app.engine();
    let k = p.k.clone();
    let Ok(Some(url)) = tokio::task::spawn_blocking(move || e.image_source(p.d, &k)).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // Immagine di un pacchetto Kiwix: si legge dal file ZIM, niente scaricamenti.
    if url.starts_with("/offline/") {
        return match tokio::task::spawn_blocking(move || super::offline::read_local(&url)).await.ok().flatten() {
            Some((bytes, ct)) => match image_type(&ct) {
                Some(ct) => reply(bytes, ct),
                None => StatusCode::NOT_FOUND.into_response(),
            },
            None => StatusCode::NOT_FOUND.into_response(),
        };
    }
    match fetch(&app.http, &url).await {
        Some((bytes, ct)) => {
            if std::fs::create_dir_all(&dir).is_ok() {
                let _ = std::fs::write(&bin, &bytes);
                let _ = std::fs::write(&kind, ct);
                if WRITES.fetch_add(1, Ordering::Relaxed) % 200 == 199 {
                    let (d, max) = (dir.clone(), crate::config::current().server.thumbs_cache_mb * 1_048_576);
                    tokio::task::spawn_blocking(move || prune(&d, max));
                }
            }
            reply(bytes, ct)
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_immagini_sicure() {
        assert!(valid_key("og") && valid_key("v") && valid_key("3") && !valid_key("../etc") && !valid_key("123"));
        assert_eq!(image_type("image/jpeg; charset=binary"), Some("image/jpeg"));
        assert_eq!(image_type("image/svg+xml"), None);
        assert_eq!(image_type("text/html"), None);
    }
}
