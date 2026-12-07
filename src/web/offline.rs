// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! «Leggi offline»: le voci dei pacchetti Kiwix lette dai file ZIM tenuti dopo
//! l'import (kiwix.keep_files), all'indirizzo /offline/<pacchetto>/<voce>, con
//! il loro stile e i link interni (relativi) che restano dentro il file. Niente
//! risorse esterne: chi legge non contatta Wikipedia né altri siti.

use super::AppState;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Pacchetto da cui leggere: nome, file ZIM e regola degli indirizzi.
#[derive(Clone)]
struct Pack {
    name: String,
    file: PathBuf,
    url_prefix: String,
    zim_prefix: String,
    /// Titolo dal catalogo («Enciclopedia Medica Wikimed») e versione («2026-10»), per la barra.
    title: String,
    version: String,
}

/// Pacchetti importati che si possono leggere, dallo stato (riletto quando cambia).
static PACKS: Mutex<Option<(SystemTime, Vec<Pack>)>> = Mutex::new(None);
/// File ZIM aperti.
static OPEN: Mutex<Option<HashMap<PathBuf, Arc<zim::Zim>>>> = Mutex::new(None);

fn packs(data: &Path) -> Vec<Pack> {
    let state = crate::kiwix::State::path(data);
    let mtime = std::fs::metadata(&state).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    let mut g = PACKS.lock().unwrap_or_else(|e| e.into_inner());
    if g.as_ref().is_none_or(|(t, _)| *t != mtime) {
        let dir = crate::kiwix::dir(data);
        let catalog = crate::kiwix::catalog::Catalog::load(data);
        let mut list: Vec<Pack> = crate::kiwix::State::load(data)
            .packages
            .into_iter()
            .filter(|(_, s)| !s.url_prefix.is_empty())
            .map(|(name, s)| {
                let title = catalog.as_ref().and_then(|c| c.find(&name)).map(|e| e.title.clone()).unwrap_or_else(|| name.clone());
                Pack { file: dir.join(&s.file), url_prefix: s.url_prefix, zim_prefix: s.zim_prefix, title, version: s.version, name }
            })
            .collect();
        // Prima i prefissi più lunghi (https://devdocs.io/rust/ prima di https://devdocs.io/).
        list.sort_by_key(|p| std::cmp::Reverse(p.url_prefix.len()));
        *g = Some((mtime, list));
    }
    g.as_ref().map(|(_, m)| m.clone()).unwrap_or_default()
}

/// Pagine importate dai pacchetti offline (Kiwix), per contarle a parte nella pagina
/// iniziale e nelle statistiche; lo stato si rilegge solo quando cambia.
static PAGES: Mutex<Option<(SystemTime, u64)>> = Mutex::new(None);

pub fn pages(data: &Path) -> u64 {
    let state = crate::kiwix::State::path(data);
    let mtime = std::fs::metadata(&state).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    let mut g = PAGES.lock().unwrap_or_else(|e| e.into_inner());
    if g.as_ref().is_none_or(|(t, _)| *t != mtime) {
        let n = crate::kiwix::State::load(data).packages.values().map(|s| s.pages as u64).sum();
        *g = Some((mtime, n));
    }
    g.map(|(_, n)| n).unwrap_or(0)
}

/// Cartella dei dati del server (per i link nei risultati, che non la ricevono).
static DATA: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn set_data(data: &Path) {
    let _ = DATA.set(data.to_path_buf());
}

/// Modalità offline (kiwix.offline_mode): i link dei risultati aprono la copia offline.
pub fn mode() -> bool {
    crate::config::current().kiwix.offline_mode
}

/// Dove porta il link di un risultato: in modalità offline la copia offline, se
/// c'è; altrimenti l'indirizzo originale.
pub fn target(url: &str) -> String {
    if mode() {
        if let Some(u) = link(url) {
            return u;
        }
    }
    url.to_string()
}

/// Il pulsante «Leggi offline», solo fuori dalla modalità offline (dove è già il link principale).
pub fn pill(url: &str) -> Option<String> {
    if mode() { None } else { link(url) }
}

/// Il link «Leggi offline» di una pagina, se viene da un pacchetto il cui file c'è ancora.
pub fn link(url: &str) -> Option<String> {
    let url = url.split('#').next().unwrap_or(url);
    // Solo se la voce c'è davvero nel file: un pacchetto può avere una parte del
    // sito (Wikimed è solo la medicina di Wikipedia) e le altre pagine vengono dal crawler.
    packs(DATA.get()?).into_iter().filter(|p| url.starts_with(&p.url_prefix)).find_map(|p| {
        let rest = &url[p.url_prefix.len()..];
        let path = format!("{}{}", p.zim_prefix, decode_path(rest));
        let z = open(&p.file)?;
        z.find_by_path(zim::Namespace::UserContent, &path).ok().flatten()?;
        Some(format!("/offline/{}/{}{rest}", p.name, encode_path(&p.zim_prefix)))
    })
}

/// Percorso con le sequenze %XX decodificate (come sta nel file ZIM).
fn decode_path(p: &str) -> String {
    let b = p.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&p[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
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

/// Una risorsa di un pacchetto dal suo indirizzo locale (/offline/<pacchetto>/<percorso>),
/// per le miniature delle immagini: contenuto e tipo.
pub fn read_local(path: &str) -> Option<(Vec<u8>, String)> {
    let rest = path.strip_prefix("/offline/")?;
    let (name, inner) = rest.split_once('/')?;
    let p = packs(DATA.get()?).into_iter().find(|p| p.name == name)?;
    let z = open(&p.file)?;
    match lookup(&z, &decode_path(inner))? {
        Found::Page(mime, bytes) => Some((bytes, mime)),
        Found::Moved(_) => None,
    }
}

pub(crate) async fn page(State(app): State<Arc<AppState>>, headers: HeaderMap, UrlPath((name, path)): UrlPath<(String, String)>) -> Response {
    serve(app, &headers, name, path).await
}

pub(crate) async fn home(State(app): State<Arc<AppState>>, headers: HeaderMap, UrlPath(name): UrlPath<String>) -> Response {
    serve(app, &headers, name, String::new()).await
}

#[derive(serde::Deserialize)]
pub(crate) struct FindIn {
    q: Option<String>,
}

/// La casella della barra: cerca nell'indice le sole pagine del sito del pacchetto
/// (site:), che in modalità offline sono le sue voci.
pub(crate) async fn search_in(State(app): State<Arc<AppState>>, UrlPath(name): UrlPath<String>, Query(f): Query<FindIn>) -> Response {
    let q: String = f.q.unwrap_or_default().chars().take(200).collect();
    let host = packs(&app.data)
        .into_iter()
        .find(|p| p.name == name)
        .and_then(|p| url::Url::parse(&p.url_prefix).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())));
    let full = match host {
        Some(h) if !q.trim().is_empty() => format!("{} site:{h}", q.trim()),
        _ => q.trim().to_string(),
    };
    Redirect::to(&format!("/search?q={}", super::util::enc(&full))).into_response()
}

/// L'indirizzo originale di una voce (per «Pagina originale»), se il percorso è dentro il pacchetto.
fn original(p: &Pack, path: &str) -> Option<String> {
    path.strip_prefix(&p.zim_prefix).filter(|r| !r.is_empty()).map(|rest| format!("{}{}", p.url_prefix, encode_path(rest)))
}

/// La barra di Scandaglio in cima a una voce: logo (home), ricerca nel pacchetto,
/// nome e versione del pacchetto, pagina originale e indice del pacchetto. Stile
/// suo, con un identificativo unico, per non toccare quello della voce.
fn bar(p: &Pack, path: &str, prefs: &super::prefs::Prefs) -> String {
    let l = prefs.l;
    let e = super::util::esc;
    let orig = original(p, path)
        .map(|u| format!(r#"<a href="{}" rel="noopener">{}</a>"#, e(&u), e(l.t("offline.original"))))
        .unwrap_or_default();
    let scheme = prefs.theme.as_deref().unwrap_or("light dark");
    format!(
        r#"<style>#scbar{{all:initial;display:flex;align-items:center;gap:14px;flex-wrap:wrap;padding:7px 14px;font:14px/1.3 system-ui,-apple-system,"Segoe UI",sans-serif;color-scheme:{scheme};background:light-dark(#f4f7fb,#0d1a2b);color:light-dark(#0d1f33,#e2e9f2);border-bottom:1px solid light-dark(#d7e0ea,#22344d);position:relative;z-index:9999}}
#scbar *{{box-sizing:border-box;font:inherit}}#scbar a{{color:light-dark(#1a4db5,#93b9ff);text-decoration:none}}#scbar a:hover{{text-decoration:underline}}
#scbar .sc-brand{{display:inline-flex;align-items:center;gap:6px;font-weight:760;color:inherit;letter-spacing:-.02em;font-size:17px}}#scbar .sc-brand svg{{height:20px;width:auto;overflow:visible}}
#scbar .lf{{fill:light-dark(#b0127a,#f36cc3)}}#scbar .ls{{stroke:light-dark(#b0127a,#f36cc3);stroke-width:2.2}}#scbar .le{{fill:none;stroke:light-dark(#2f6fa8,#6fa3d6);stroke-width:2.2;stroke-linecap:round}}#scbar .le2{{opacity:.55}}
#scbar form{{display:flex;flex:1;min-width:180px;max-width:420px}}#scbar input{{flex:1;padding:5px 12px;border:1px solid light-dark(#c6d2df,#2c4262);border-radius:999px 0 0 999px;background:light-dark(#fff,#0a1322);color:inherit}}
#scbar button{{padding:5px 12px;border:1px solid light-dark(#c6d2df,#2c4262);border-left:0;border-radius:0 999px 999px 0;background:light-dark(#fff,#16243a);color:inherit;cursor:pointer}}
#scbar .sc-pk{{color:light-dark(#4d6074,#97a8bb);font-size:13px}}#scbar .sc-links{{display:flex;gap:14px;margin-left:auto;font-size:13px}}</style>
<div id="scbar" role="navigation" aria-label="Scandaglio"><a class="sc-brand" href="/">{brand}Scandaglio</a>
<form action="/offline-cerca/{name}" method="get" role="search"><input type="search" name="q" placeholder="{ph}" aria-label="{ph}"><button type="submit">{go}</button></form>
<span class="sc-pk">{title} · {version}</span><span class="sc-links">{orig}<a href="/offline/{name}/">{index}</a></span></div>"#,
        brand = super::layout::BRAND_SVG,
        name = e(&p.name),
        ph = e(&l.f("offline.search_in", &[("name", &p.title)])),
        go = e(l.t("layout.search")),
        title = e(&p.title),
        version = e(&p.version),
        index = e(l.t("offline.index")),
    )
}

/// Inserisce la barra subito dopo <body …> di una pagina HTML.
fn with_bar(html: Vec<u8>, bar: &str) -> Vec<u8> {
    let text = String::from_utf8_lossy(&html);
    let lower = text.to_ascii_lowercase();
    let Some(start) = lower.find("<body") else { return html };
    let Some(end) = lower[start..].find('>').map(|i| start + i + 1) else { return html };
    let mut out = String::with_capacity(text.len() + bar.len());
    out.push_str(&text[..end]);
    out.push_str(bar);
    out.push_str(&text[end..]);
    out.into_bytes()
}

async fn serve(app: Arc<AppState>, headers: &HeaderMap, name: String, path: String) -> Response {
    let Some(p) = packs(&app.data).into_iter().find(|p| p.name == name) else { return StatusCode::NOT_FOUND.into_response() };
    let (file, path2) = (p.file.clone(), path.clone());
    let found = tokio::task::spawn_blocking(move || open(&file).and_then(|z| lookup(&z, &path2))).await.ok().flatten();
    match found {
        Some(Found::Moved(to)) => Redirect::to(&format!("/offline/{name}/{}", encode_path(&to))).into_response(),
        Some(Found::Page(mime, bytes)) => {
            // Le voci (HTML) hanno la barra di Scandaglio; immagini e fogli di stile no.
            let html = mime.starts_with("text/html");
            let bytes = if html { with_bar(bytes, &bar(&p, &decode_path(&path), &super::prefs::Prefs::from_headers(headers))) } else { bytes };
            (
                [
                    (header::CONTENT_TYPE, mime),
                    // La barra dipende da lingua e tema: le pagine HTML solo nella cache del browser.
                    (header::CACHE_CONTROL, if html { "private, max-age=3600".into() } else { "public, max-age=86400".into() }),
                    // Solo ciò che sta nel file, e in una sandbox: niente script (un file ZIM
                    // potrebbe contenerne) e un'origine a parte, così una voce non può leggere
                    // i cookie né aprire pagine dell'amministrazione sullo stesso sito.
                    (header::CONTENT_SECURITY_POLICY, "default-src 'self' data:; style-src 'self' 'unsafe-inline'; img-src 'self' data:; script-src 'none'; connect-src 'none'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'self'; sandbox allow-forms allow-popups allow-popups-to-escape-sandbox allow-top-navigation-by-user-activation".into()),
                ],
                bytes,
            )
                .into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn percorsi_codificati() {
        assert_eq!(super::decode_path("Municipalit%C3%A0_2"), "Municipalità_2");
        assert_eq!(super::decode_path("100%"), "100%");
        assert_eq!(super::encode_path("Municipalità 2/x"), "Municipalit%C3%A0%202/x");
    }

    #[test]
    fn barra_dopo_il_body() {
        let out = super::with_bar(b"<html><head></head><BODY class=\"x\"><p>voce</p></body></html>".to_vec(), "<div id=\"scbar\"></div>");
        assert_eq!(String::from_utf8(out).unwrap(), "<html><head></head><BODY class=\"x\"><div id=\"scbar\"></div><p>voce</p></body></html>");
        assert_eq!(super::with_bar(b"senza corpo".to_vec(), "x"), b"senza corpo".to_vec());
        let p = super::Pack { name: "w".into(), file: Default::default(), url_prefix: "https://it.wikipedia.org/wiki/".into(), zim_prefix: String::new(), title: "W".into(), version: "1".into() };
        assert_eq!(super::original(&p, "Città di Castello").as_deref(), Some("https://it.wikipedia.org/wiki/Citt%C3%A0%20di%20Castello"));
    }
}
