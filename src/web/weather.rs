// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Meteo nella scheda del luogo: /meteo?lat=…&lon=… chiede a Open-Meteo (dati
//! CC BY 4.0, «Weather data by Open-Meteo.com») le condizioni attuali e i
//! prossimi giorni. La richiesta parte dal nostro server con le sole coordinate
//! del luogo cercato: il browser di chi cerca non contatta nessuno. Risposte
//! tenute 30 minuti per coordinate (arrotondate a 0,05°).

use super::state::AppState;
use axum::extract::{Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const API: &str = "https://api.open-meteo.com/v1/forecast";
const KEEP: Duration = Duration::from_secs(1800);

static CACHE: Mutex<Option<HashMap<(i32, i32), (Instant, Value)>>> = Mutex::new(None);

#[derive(Deserialize)]
pub(crate) struct At {
    lat: f64,
    lon: f64,
}

async fn fetch(lat: f64, lon: f64) -> anyhow::Result<Value> {
    let client = reqwest::Client::builder().user_agent(crate::crawl::user_agent()).timeout(Duration::from_secs(4)).build()?;
    let url = format!(
        "{API}?latitude={lat:.3}&longitude={lon:.3}&current=temperature_2m,weather_code,wind_speed_10m&daily=temperature_2m_max,temperature_2m_min,weather_code&timezone=auto&forecast_days=4"
    );
    let v: Value = client.get(url).send().await?.error_for_status()?.json().await?;
    let d = &v["daily"];
    let days: Vec<Value> = (1..4)
        .filter_map(|i| Some(json!({ "date": d["time"][i].as_str()?, "max": d["temperature_2m_max"][i].as_f64()?, "min": d["temperature_2m_min"][i].as_f64()?, "code": d["weather_code"][i].as_i64()? })))
        .collect();
    Ok(json!({
        "temp": v["current"]["temperature_2m"],
        "code": v["current"]["weather_code"],
        "wind": v["current"]["wind_speed_10m"],
        "max": d["temperature_2m_max"][0],
        "min": d["temperature_2m_min"][0],
        "days": days,
    }))
}

pub(crate) async fn weather(State(_app): State<Arc<AppState>>, Query(at): Query<At>) -> Response {
    if !crate::config::current().maps.weather || !(-90.0..=90.0).contains(&at.lat) || !(-180.0..=180.0).contains(&at.lon) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let key = ((at.lat * 20.0).round() as i32, (at.lon * 20.0).round() as i32);
    let hit = CACHE.lock().unwrap().as_ref().and_then(|m| m.get(&key).filter(|(t, _)| t.elapsed() < KEEP).map(|(_, v)| v.clone()));
    let v = match hit {
        Some(v) => v,
        None => match fetch(at.lat, at.lon).await {
            Ok(v) => {
                let mut g = CACHE.lock().unwrap();
                let m = g.get_or_insert_with(HashMap::new);
                if m.len() > 5000 {
                    m.retain(|_, (t, _)| t.elapsed() < KEEP);
                }
                m.insert(key, (Instant::now(), v.clone()));
                v
            }
            Err(e) => {
                tracing::debug!("meteo: {e:#}");
                return StatusCode::BAD_GATEWAY.into_response();
            }
        },
    };
    ([(header::CACHE_CONTROL, "public, max-age=900")], axum::Json(v)).into_response()
}
