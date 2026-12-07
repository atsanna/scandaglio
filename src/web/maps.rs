// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Scheda Mappe: pagina con MapLibre, ricerca dei luoghi (GeoNames), tile e file
//! statici letti da data/mappe. Nessuna richiesta a server esterni.

use super::layout::{brand, page, title, SEARCH_ICON};
use super::params::Params;
use super::prefs::Prefs;
use super::state::AppState;
use super::util::esc;
use crate::i18n::L;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Json, Response};
use serde::Deserialize;
use std::sync::Arc;

const SCRIPT: &str = include_str!("maps.js");
const CLASSES: &str = "PAHTLSRVUX";
/// Categorie dei punti di interesse (le stesse chiavi dello script della mappa).
const POI_GROUPS: [&str; 28] = [
    "food", "cafe", "bar", "hotel", "museum", "theatre", "sight", "worship", "school", "library", "hospital", "pharmacy", "health", "grocery", "shop", "park",
    "beach", "station", "bus", "transport", "parking", "fuel", "bank", "post", "police", "townhall", "sport", "peak",
];

/// Paese preferito nei risultati, secondo la lingua dell'interfaccia.
fn country(l: L) -> &'static str {
    match l.code() {
        "it" => "IT",
        "fr" => "FR",
        "de" => "DE",
        "es" => "ES",
        "pt" => "PT",
        _ => "",
    }
}

pub(crate) async fn maps_page(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(p): Query<Params>) -> Response {
    let prefs = Prefs::from_headers(&headers);
    let l = prefs.l;
    if !crate::config::current().maps.enabled {
        return super::layout::error_page(&prefs, l.t("maps.disabled"));
    }
    let ready = !crate::maps::packages::downloaded(&app.data).is_empty();
    let kinds: Vec<String> = CLASSES.chars().map(|c| format!(r#""{c}":"{}""#, esc(l.t(&format!("maps.kind.{c}"))))).collect();
    let texts = format!(
        r#"{{"lang":"{}","relief":"{}","map":"{}","labels":"{}","tilt":{},"shadow":{},"maxpitch":{},"poi":{},"poib":"{}","poit":"{}","num":"{}","numt":"{}","sat":"{}","b3d":"{}","webgl":"{}","none":"{}","pop":"{}","web":"{}","kinds":{{{}}}}}"#,
        l.code(),
        esc(l.t("maps.relief")),
        esc(l.t("maps.map")),
        esc(l.t("maps.labels")),
        crate::config::current().maps.tilt_3d,
        crate::config::current().maps.shadow_3d,
        crate::config::current().maps.max_pitch,
        // JSON già valido: l'attributo data-t intero viene poi messo in HTML una volta sola.
        serde_json::Value::Object(POI_GROUPS.iter().map(|k| (k.to_string(), serde_json::Value::from(l.t(&format!("maps.poi.{k}"))))).collect()),
        esc(l.t("maps.bpoi")),
        esc(l.t("maps.bpoi_title")),
        esc(l.t("maps.bnum")),
        esc(l.t("maps.bnum_title")),
        esc(l.t("maps.sat")),
        esc(l.t("maps.b3d")),
        esc(l.t("maps.webgl")),
        esc(l.t("maps.none")),
        esc(l.t("maps.population")),
        esc(l.t("maps.search_web")),
        kinds.join(",")
    );
    let ph = esc(l.t("maps.placeholder"));
    let body = format!(
        r#"<div class="mapapp"><header class="maptop">{}<form action="/mappe" method="get" role="search" id="mf"><div class="search">
<input id="q" name="q" type="search" value="{}" aria-label="{ph}" placeholder="{ph}" autocomplete="off" spellcheck="false" enterkeyhint="search">
<button type="submit" aria-label="{ph}">{SEARCH_ICON}</button></div></form>{}</header>
<aside id="mp" hidden></aside><div id="map" data-t="{}">{}</div></div>
<link rel="stylesheet" href="/mappe/lib/maplibre-gl.css"><script src="/mappe/lib/maplibre-gl.js"></script>"#,
        brand(l),
        esc(&p.q()),
        super::verticals::tabs(&p, l, Some("maps")),
        esc(&texts),
        if ready { String::new() } else { format!(r#"<p class="mapmissing">{}</p>"#, l.t("maps.missing")) }
    );
    page(&title(l, "maps.page"), &prefs, &body, &format!("<script>{{{SCRIPT}}}</script>")).into_response()
}

#[derive(Deserialize)]
pub(crate) struct Find {
    q: String,
}

pub(crate) async fn maps_search(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(f): Query<Find>) -> Response {
    let l = Prefs::from_headers(&headers).l;
    let q: String = f.q.chars().take(200).collect();
    let data = app.data.clone();
    // Con un numero civico prima gli indirizzi, poi i luoghi.
    let res = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<crate::maps::places::Place>> {
        let mut list = crate::maps::serve::search_addresses(&data, &q, 8, l.code())?;
        let places = crate::maps::serve::search(&data, &q, country(l), l.code(), 12)?;
        let pois = crate::maps::serve::search_pois(&data, &q, 6, l.code())?;
        // Il nome esatto di un luogo («la caletta») viene prima dei punti di interesse.
        let exact = places.first().is_some_and(|p| p.name.eq_ignore_ascii_case(q.trim()));
        if exact {
            list.extend(places);
            list.extend(pois);
        } else {
            list.extend(pois);
            list.extend(places);
        }
        list.truncate(14);
        Ok(list)
    })
    .await;
    match res {
        Ok(Ok(list)) => Json(list).into_response(),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, "[]").into_response(),
    }
}

#[derive(Deserialize)]
pub(crate) struct Near {
    lat: f64,
    lon: f64,
}

/// Il comune più vicino a un punto: {"town": "Roma"} (o null).
pub(crate) async fn maps_near(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(n): Query<Near>) -> Response {
    let data = app.data.clone();
    let lang = Prefs::from_headers(&headers).l.code();
    let town = tokio::task::spawn_blocking(move || crate::maps::serve::nearest_town(&data, n.lat, n.lon, lang).ok().flatten()).await.ok().flatten();
    ([(header::CACHE_CONTROL, "public, max-age=86400")], Json(serde_json::json!({ "town": town }))).into_response()
}

pub(crate) async fn maps_style(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let l = Prefs::from_headers(&headers).l;
    let info = crate::maps::serve::info(&app.data);
    let max = info.map_or(crate::config::current().maps.max_zoom, |(z, _)| z);
    let mut style = crate::maps::style::style(l.code(), max);
    // Vista limitata ai pacchetti scaricati: la pagina usa il riquadro come confine.
    if let Some((_, b)) = info {
        style["metadata"] = serde_json::json!({ "scandaglio:bounds": b });
    }
    if let Some((min, max)) = crate::maps::serve::sat_info(&app.data) {
        crate::maps::style::add_satellite(&mut style, min, max);
    }
    if let Some((min, max, b)) = crate::maps::serve::ortho_info(&app.data) {
        crate::maps::style::add_ortho(&mut style, min, max, b);
    }
    if let Some(z) = crate::maps::serve::dem_info(&app.data) {
        crate::maps::style::add_terrain(&mut style, z);
    }
    // Indirizzi delle tile con la versione dell'archivio (vedi serve::versions).
    let (sat, orto, dem) = crate::maps::serve::versions(&app.data);
    for (src, v) in [("sat", sat), ("orto", orto), ("dem", dem), ("dem-hs", dem)] {
        if let Some(tiles) = style["sources"][src]["tiles"].as_array_mut() {
            for t in tiles {
                if let Some(u) = t.as_str() {
                    *t = serde_json::Value::from(format!("{u}?v={v}"));
                }
            }
        }
    }
    ([(header::CACHE_CONTROL, "no-cache")], Json(style)).into_response()
}

pub(crate) async fn maps_tile(State(app): State<Arc<AppState>>, Path((z, x, y)): Path<(u8, u32, u32)>) -> Response {
    let data = app.data.clone();
    let t = tokio::task::spawn_blocking(move || crate::maps::serve::tile(&data, z, x, y)).await;
    let cache = (header::CACHE_CONTROL, "public, max-age=86400");
    match t {
        Ok(Ok(Some((bytes, gz)))) => {
            let mut r = ([(header::CONTENT_TYPE, "application/vnd.mapbox-vector-tile"), cache], bytes).into_response();
            if gz {
                r.headers_mut().insert(header::CONTENT_ENCODING, header::HeaderValue::from_static("gzip"));
            }
            r
        }
        // Tile assente (mare aperto o fuori dall'area scaricata): tile vuota.
        Ok(Ok(None)) => ([cache], Vec::<u8>::new()).into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

pub(crate) async fn maps_sat(State(app): State<Arc<AppState>>, Path((z, x, y)): Path<(u8, u32, u32)>) -> Response {
    let data = app.data.clone();
    let cache = (header::CACHE_CONTROL, "public, max-age=86400");
    match tokio::task::spawn_blocking(move || crate::maps::serve::sat_tile(&data, z, x, y)).await {
        Ok(Ok(Some(bytes))) => ([(header::CONTENT_TYPE, "image/webp"), cache], bytes).into_response(),
        // Nessuna tile: non va ricordata, l'archivio può arrivare o crescere.
        Ok(Ok(None)) => (StatusCode::NO_CONTENT, [(header::CACHE_CONTROL, "no-cache")]).into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

pub(crate) async fn maps_ortho(State(app): State<Arc<AppState>>, Path((z, x, y)): Path<(u8, u32, u32)>) -> Response {
    let data = app.data.clone();
    let cache = (header::CACHE_CONTROL, "public, max-age=86400");
    match tokio::task::spawn_blocking(move || crate::maps::serve::ortho_tile(&data, z, x, y)).await {
        Ok(Ok(Some(bytes))) => ([(header::CONTENT_TYPE, "image/webp"), cache], bytes).into_response(),
        // Nessuna tile: non va ricordata, l'archivio può arrivare o crescere.
        Ok(Ok(None)) => (StatusCode::NO_CONTENT, [(header::CACHE_CONTROL, "no-cache")]).into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

pub(crate) async fn maps_dem(State(app): State<Arc<AppState>>, Path((z, x, y)): Path<(u8, u32, u32)>) -> Response {
    let data = app.data.clone();
    let cache = (header::CACHE_CONTROL, "public, max-age=604800");
    match tokio::task::spawn_blocking(move || crate::maps::serve::dem_tile(&data, z, x, y)).await {
        Ok(Ok(Some(bytes))) => ([(header::CONTENT_TYPE, "image/png"), cache], bytes).into_response(),
        // Nessuna tile: non va ricordata, l'archivio può arrivare o crescere.
        Ok(Ok(None)) => (StatusCode::NO_CONTENT, [(header::CACHE_CONTROL, "no-cache")]).into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// File di MapLibre: solo i tre scaricati da «scandaglio mappe».
pub(crate) async fn maps_lib(State(app): State<Arc<AppState>>, Path(file): Path<String>) -> Response {
    let mime = match file.as_str() {
        "maplibre-gl.js" => "text/javascript; charset=utf-8",
        "maplibre-gl.css" => "text/css; charset=utf-8",
        "LICENSE.txt" => "text/plain; charset=utf-8",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    static_file(&crate::maps::dir(&app.data).join("maplibre").join(&file), mime).await
}

/// Glifi dei font: nome fra quelli scaricati e intervallo «0-255.pbf».
pub(crate) async fn maps_font(State(app): State<Arc<AppState>>, Path((stack, range)): Path<(String, String)>) -> Response {
    let font = stack.split(',').map(str::trim).find(|f| crate::maps::assets::FONTS.contains(f));
    let valid = range.strip_suffix(".pbf").and_then(|r| r.split_once('-')).is_some_and(|(a, b)| a.parse::<u32>().is_ok() && b.parse::<u32>().is_ok());
    let Some(font) = font.filter(|_| valid) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    static_file(&crate::maps::dir(&app.data).join("fonts").join(font).join(&range), "application/x-protobuf").await
}

async fn static_file(path: &std::path::Path, mime: &'static str) -> Response {
    match tokio::fs::read(path).await {
        Ok(b) => ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "public, max-age=604800")], b).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Zoom adatto a mostrare un luogo: città più grandi più da lontano.
fn zoom_for(p: &crate::maps::places::Place) -> u8 {
    let k = p.kind.as_str();
    match k.chars().next() {
        Some('P') if p.population > 1_000_000 => 9,
        Some('P') if p.population > 100_000 => 11,
        Some('P') => 12,
        Some('A') if k == "A.PCLI" => 4,
        Some('A') if k == "A.ADM1" => 6,
        Some('A') if k == "A.ADM2" => 8,
        Some('A') => 11,
        _ => 11,
    }
}

/// Scheda del luogo accanto ai risultati, come nei motori noti: piccola mappa,
/// nome, tipo e abitanti; un clic apre la scheda Mappe. Solo se la ricerca è il
/// nome esatto di una città, area, acqua, rilievo o zona.
pub(crate) fn place_card(data: &std::path::Path, q: &str, l: L) -> Option<(String, &'static str)> {
    if !crate::config::current().maps.enabled || q.trim().chars().count() < 3 || crate::maps::packages::downloaded(data).is_empty() {
        return None;
    }
    let found = crate::maps::serve::search(data, q.trim(), country(l), l.code(), 1).ok()?.into_iter().next();
    let found = match found {
        // Città, aree, acque, rilievi, zone e luoghi singoli (monumenti, siti antichi…) col nome esatto.
        Some(f) if f.name.to_lowercase() == q.trim().to_lowercase() && "PAHTLS".contains(f.kind.chars().next().unwrap_or('X')) => f,
        // Non è il nome di un luogo: forse un punto di interesse («farmacia siniscola»).
        _ => return poi_card(data, q, l),
    };
    let class = found.kind.chars().next().unwrap_or('S');
    let z = zoom_for(&found);
    let pop = if found.population > 0 { format!(" · {} {}", super::fmt_int_l(found.population as u64, l), l.t("maps.inhabitants")) } else { String::new() };
    let wx = if crate::config::current().maps.weather {
        let t = serde_json::json!({
            "names": WX.iter().map(|k| l.t(&format!("maps.wx.{k}"))).collect::<Vec<_>>(),
            "days": l.t("date.weekdays_short").split(',').map(str::trim).collect::<Vec<_>>(),
            "wind": l.t("maps.wx_wind"),
        });
        format!(r#"<div class="pcw" data-t="{}" hidden></div>"#, esc(&t.to_string()))
    } else {
        String::new()
    };
    let credit = if wx.is_empty() { String::new() } else { format!(" · {}", l.t("maps.wx_source")) };
    let html = format!(
        r#"<a class="placecard" href="/mappe?q={}#m={z}/{}/{}"><div id="minimap" data-lat="{}" data-lon="{}" data-z="{z}"></div><div class="pc"><b>{}</b><span>{} · {}{pop}</span>{wx}<span class="osm">© OpenStreetMap{credit}</span></div></a>"#,
        super::util::enc(&found.name),
        found.lat,
        found.lon,
        found.lat,
        found.lon,
        esc(&found.name),
        esc(l.t(&format!("maps.kind.{class}"))),
        esc(&found.country),
    );
    Some((html, MINI_SCRIPT))
}

/// Il punto di interesse che corrisponde alla ricerca, con la sua categoria
/// tradotta e il comune: solo se il nome è proprio la ricerca («pantheon») o se
/// la ricerca ha più parole e le ritrova tutte (nel punto o nella località:
/// «distributore esso la caletta»). Usato dalla scheda e dalla panoramica AI.
struct PoiMatch {
    list: Vec<crate::maps::places::Place>,
    label: String,
    town: String,
}

fn poi_match(data: &std::path::Path, q: &str, l: L) -> Option<PoiMatch> {
    let q = q.trim();
    let named = crate::maps::serve::search_pois_named(data, q, 6, l.code()).ok()?;
    let (p, names) = named.first()?;
    let kind = p.kind.strip_prefix("S.").unwrap_or(&p.kind);
    // Una parola sola: il nome (in una qualsiasi lingua: «colosseum») deve essere
    // proprio quello e la categoria una vera (niente armadietti per pacchi
    // «Amazon» cercando «amazon»).
    let exact = names.iter().any(|n| n.to_lowercase() == q.to_lowercase());
    if q.split_whitespace().count() < 2 && (!exact || crate::maps::pois::group(kind).is_none()) {
        return None;
    }
    let list: Vec<crate::maps::places::Place> = named.iter().map(|(p, _)| p.clone()).collect();
    let p = &list[0];
    let label = poi_label(kind, l);
    let town = match p.name.split_once(", ") {
        Some((_, t)) => t.to_string(),
        None => crate::maps::serve::nearest_town(data, p.lat, p.lon, l.code()).ok().flatten().unwrap_or_default(),
    };
    Some(PoiMatch { list, label, town })
}

fn poi_label(kind: &str, l: L) -> String {
    let kind = kind.strip_prefix("S.").unwrap_or(kind);
    crate::maps::pois::group(kind).map(|g| l.t(&format!("maps.poi.{g}")).to_string()).unwrap_or_else(|| kind.replace('_', " "))
}

/// Scheda di un punto di interesse; il clic apre la mappa centrata sul punto,
/// «altri sulla mappa» rifà la ricerca nella scheda Mappe.
fn poi_card(data: &std::path::Path, q: &str, l: L) -> Option<(String, &'static str)> {
    let m = poi_match(data, q, l)?;
    let p = &m.list[0];
    let town = if p.name.contains(", ") || m.town.is_empty() { String::new() } else { format!(" · {}", m.town) };
    let more = if m.list.len() > 1 {
        format!(r#"<span class="more">{}</span>"#, esc(&l.f("maps.more_on_map", &[("n", &(m.list.len() - 1))])))
    } else {
        String::new()
    };
    let html = format!(
        r#"<a class="placecard" href="/mappe?q={}#m=18/{}/{}"><div id="minimap" data-lat="{}" data-lon="{}" data-z="17"></div><div class="pc"><b>{}</b><span>{}{town}</span>{more}<span class="osm">© OpenStreetMap</span></div></a>"#,
        super::util::enc(q.trim()),
        p.lat,
        p.lon,
        p.lat,
        p.lon,
        esc(&p.name),
        esc(&m.label),
    );
    Some((html, MINI_SCRIPT))
}

/// La scheda della mappa come fonte per la panoramica AI (titolo, indirizzo della
/// mappa centrata sul punto, testo): il luogo di GeoNames col nome esatto o il
/// punto di interesse, con i punti simili vicini. None se la ricerca non è un luogo.
pub(crate) fn ai_place(data: &std::path::Path, q: &str, l: L) -> Option<(String, String, String)> {
    if !crate::config::current().maps.enabled || q.trim().chars().count() < 3 || crate::maps::packages::downloaded(data).is_empty() {
        return None;
    }
    let url = |lat: f64, lon: f64, z: u8| format!("/mappe?q={}#m={z}/{lat}/{lon}", super::util::enc(q.trim()));
    let place = crate::maps::serve::search(data, q.trim(), country(l), l.code(), 1).ok()?.into_iter().next();
    if let Some(f) = place.filter(|f| f.name.to_lowercase() == q.trim().to_lowercase() && "PAHTLS".contains(f.kind.chars().next().unwrap_or('X'))) {
        let class = f.kind.chars().next().unwrap_or('S');
        let pop = if f.population > 0 { format!(", {} {}", f.population, l.t("maps.inhabitants")) } else { String::new() };
        let text = format!("{}: {} ({}{pop}). Coordinate {:.5}, {:.5}. Fonte: GeoNames, mappa OpenStreetMap.", f.name, l.t(&format!("maps.kind.{class}")), f.country, f.lat, f.lon);
        return Some((f.name.clone(), url(f.lat, f.lon, zoom_for(&f)), text));
    }
    let m = poi_match(data, q, l)?;
    let p = &m.list[0];
    let mut text = format!("{}: {}", p.name, m.label);
    if !m.town.is_empty() && !p.name.contains(", ") {
        text.push_str(&format!(", {}", m.town));
    }
    text.push_str(&format!(". Coordinate {:.5}, {:.5}. Fonte: OpenStreetMap (mappa di Scandaglio).", p.lat, p.lon));
    if m.list.len() > 1 {
        let others: Vec<String> = m.list[1..].iter().map(|o| format!("{} ({})", o.name, poi_label(&o.kind, l))).collect();
        text.push_str(&format!(" Altri punti simili nella zona: {}.", others.join("; ")));
    }
    Some((p.name.clone(), url(p.lat, p.lon, 18), text))
}

/// Gruppi dei codici meteo WMO, nell'ordine usato dallo script.
const WX: [&str; 9] = ["clear", "partly", "cloudy", "fog", "drizzle", "rain", "snow", "showers", "storm"];

/// Carica MapLibre solo quando la pagina ha la scheda del luogo; poi il meteo.
const MINI_SCRIPT: &str = r##"<script>{const d=document.getElementById("minimap");if(d){const c=document.createElement("link");c.rel="stylesheet";c.href="/mappe/lib/maplibre-gl.css";document.head.append(c);const j=document.createElement("script");j.src="/mappe/lib/maplibre-gl.js";j.onload=async()=>{try{const s=await(await fetch("/mappe/stile.json")).json();s.glyphs=location.origin+s.glyphs;s.sources.osm.tiles=s.sources.osm.tiles.map(u=>location.origin+u);const at=[+d.dataset.lon,+d.dataset.lat];const m=new maplibregl.Map({container:d,style:s,center:at,zoom:+d.dataset.z,interactive:false,attributionControl:false});new maplibregl.Marker({color:"#d33"}).setLngLat(at).addTo(m)}catch(e){d.remove()}};document.head.append(j);const w=document.querySelector(".pcw");if(w){const T=JSON.parse(w.dataset.t);const g=c=>c==0?0:c<=2?1:c==3?2:c<=48?3:c<=57?4:c<=67?5:c<=77?6:c<=82?7:c<=86?6:8;const I=["☀","⛅","☁","🌫","🌦","🌧","❄","🌦","⛈"];const r=x=>Math.round(x);fetch("/meteo?lat="+d.dataset.lat+"&lon="+d.dataset.lon).then(x=>x.ok?x.json():null).then(v=>{if(!v)return;const k=g(v.code);let h=`<span class="now"><i>${I[k]}</i><b>${r(v.temp)}°C</b> ${T.names[k]} · ${r(v.min)}°/${r(v.max)}° · ${T.wind.replace("{v}",r(v.wind))}</span><span class="days">`;for(const x of v.days){const wd=T.days[(new Date(x.date+"T12:00").getDay()+6)%7];h+=`<span>${wd} <i>${I[g(x.code)]}</i> ${r(x.max)}°/${r(x.min)}°</span>`}w.innerHTML=h+"</span>";w.hidden=false}).catch(()=>{})}}}</script>"##;
