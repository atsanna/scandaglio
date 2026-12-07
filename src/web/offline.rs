// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! «Read offline»: the articles of Kiwix packages read from the ZIM files kept after
//! the import (kiwix.keep_files), at /offline/<package>/<article>, with
//! their own style and internal (relative) links that stay inside the file. No
//! external resources: readers do not contact Wikipedia or other sites.

use super::AppState;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Package to read from: name, ZIM file and address rule.
#[derive(Clone)]
struct Pack {
    name: String,
    file: PathBuf,
    url_prefix: String,
    zim_prefix: String,
    /// Title from the catalog («Enciclopedia Medica Wikimed») and version («2026-10»), for the bar.
    title: String,
    version: String,
}

/// Imported packages that can be read, from the state (re-read when it changes).
static PACKS: Mutex<Option<(SystemTime, Vec<Pack>)>> = Mutex::new(None);
/// Open ZIM files.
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
        // Longest prefixes first (https://devdocs.io/rust/ before https://devdocs.io/).
        list.sort_by_key(|p| std::cmp::Reverse(p.url_prefix.len()));
        *g = Some((mtime, list));
    }
    g.as_ref().map(|(_, m)| m.clone()).unwrap_or_default()
}

/// Pages imported from the offline packages (Kiwix), to count them separately on the home
/// page and in the statistics; the state is re-read only when it changes.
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

/// Data folder of the server (for the links in the results, which do not receive it).
static DATA: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn set_data(data: &Path) {
    let _ = DATA.set(data.to_path_buf());
}

/// Offline mode (kiwix.offline_mode): result links open the offline copy.
pub fn mode() -> bool {
    crate::config::current().kiwix.offline_mode
}

/// Where a result link leads: in offline mode the offline copy, if there is
/// one; otherwise the original address.
pub fn target(url: &str) -> String {
    if mode() {
        if let Some(u) = link(url) {
            return u;
        }
    }
    url.to_string()
}

/// The «Read offline» button, only outside offline mode (where it is already the main link).
pub fn pill(url: &str) -> Option<String> {
    if mode() { None } else { link(url) }
}

/// The «Read offline» link of a page, if it comes from a package whose file is still there.
pub fn link(url: &str) -> Option<String> {
    let url = url.split('#').next().unwrap_or(url);
    // Only if the article is really in the file: a package may hold only part of the
    // site (Wikimed is only Wikipedia's medicine) and the other pages come from the crawler.
    packs(DATA.get()?).into_iter().filter(|p| url.starts_with(&p.url_prefix)).find_map(|p| {
        let rest = &url[p.url_prefix.len()..];
        let path = format!("{}{}", p.zim_prefix, decode_path(rest));
        let z = open(&p.file)?;
        z.find_by_path(zim::Namespace::UserContent, &path).ok().flatten()?;
        Some(format!("/offline/{}/{}{rest}", p.name, encode_path(&p.zim_prefix)))
    })
}

/// Path with the %XX sequences decoded (as stored in the ZIM file).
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
        // Redirects and main page: go to the real address, so relative links work.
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

/// Path with special characters encoded (the «/» stay).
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

/// A package resource from its local address (/offline/<package>/<path>),
/// for image thumbnails: content and type.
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

/// The bar's search box: searches the index for only the pages of the package's site
/// (site:), which in offline mode are its articles.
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

/// The original address of an article (for «Original page»), if the path is inside the package.
fn original(p: &Pack, path: &str) -> Option<String> {
    path.strip_prefix(&p.zim_prefix).filter(|r| !r.is_empty()).map(|rest| format!("{}{}", p.url_prefix, encode_path(rest)))
}

/// The Scandaglio bar at the top of an article: logo (home), search in the package,
/// package name and version, original page and package index. Its own style,
/// with a unique identifier, so as not to touch the article's.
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
<form action="/offline-search/{name}" method="get" role="search"><input type="search" name="q" placeholder="{ph}" aria-label="{ph}"><button type="submit">{go}</button></form>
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

/// Inserts the bar right after <body …> of an HTML page.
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
            // Articles (HTML) get the Scandaglio bar; images and stylesheets do not.
            let html = mime.starts_with("text/html");
            let bytes = if html { with_bar(bytes, &bar(&p, &decode_path(&path), &super::prefs::Prefs::from_headers(headers))) } else { bytes };
            (
                [
                    (header::CONTENT_TYPE, mime),
                    // The bar depends on language and theme: HTML pages only in the browser cache.
                    (header::CACHE_CONTROL, if html { "private, max-age=3600".into() } else { "public, max-age=86400".into() }),
                    // Only what is in the file, and in a sandbox: no scripts (a ZIM file
                    // might contain some) and a separate origin, so an article cannot read
                    // the cookies or open administration pages on the same site.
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
    fn encoded_paths() {
        assert_eq!(super::decode_path("Municipalit%C3%A0_2"), "Municipalità_2");
        assert_eq!(super::decode_path("100%"), "100%");
        assert_eq!(super::encode_path("Municipalità 2/x"), "Municipalit%C3%A0%202/x");
    }

    #[test]
    fn bar_after_body() {
        let out = super::with_bar(b"<html><head></head><BODY class=\"x\"><p>voce</p></body></html>".to_vec(), "<div id=\"scbar\"></div>");
        assert_eq!(String::from_utf8(out).unwrap(), "<html><head></head><BODY class=\"x\"><div id=\"scbar\"></div><p>voce</p></body></html>");
        assert_eq!(super::with_bar(b"senza corpo".to_vec(), "x"), b"senza corpo".to_vec());
        let p = super::Pack { name: "w".into(), file: Default::default(), url_prefix: "https://it.wikipedia.org/wiki/".into(), zim_prefix: String::new(), title: "W".into(), version: "1".into() };
        assert_eq!(super::original(&p, "Città di Castello").as_deref(), Some("https://it.wikipedia.org/wiki/Citt%C3%A0%20di%20Castello"));
    }
}
