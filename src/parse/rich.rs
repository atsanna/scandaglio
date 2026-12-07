// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Dati strutturati schema.org (JSON-LD) per i risultati arricchiti:
//! valutazioni, ricette, eventi, prodotti, domande frequenti, video.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Rich {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviews: Option<u32>,
    /// Minuti totali di una ricetta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub servings: Option<String>,
    /// Inizio di un evento (secondi Unix) e luogo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faq: Vec<(String, String)>,
    /// Video: miniatura e durata in secondi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_thumb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_secs: Option<u32>,
}

impl Rich {
    pub fn is_empty(&self) -> bool {
        *self == Rich::default()
    }
}

/// Tutti gli oggetti di un blocco JSON-LD, anche dentro @graph e liste.
fn objects(v: &Value, out: &mut Vec<Value>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| objects(x, out)),
        Value::Object(o) => {
            if let Some(g) = o.get("@graph") {
                objects(g, out);
            }
            out.push(v.clone());
        }
        _ => {}
    }
}

fn types(o: &Value) -> Vec<String> {
    match o.get("@type") {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
        _ => vec![],
    }
}

fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.replace(',', ".").trim().parse().ok(),
        _ => None,
    }
}

fn text(v: Option<&Value>) -> Option<String> {
    let s = match v? {
        Value::String(s) => s.clone(),
        Value::Object(o) => o.get("name").and_then(|n| n.as_str()).map(String::from)?,
        Value::Array(a) => return text(a.first()),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let s = super::extract::collapse(&s);
    (!s.is_empty()).then(|| s.chars().take(160).collect())
}

/// Durata ISO 8601 ("PT1H30M", "PT45M", "P0DT2H") → secondi.
pub fn iso_duration(s: &str) -> Option<u32> {
    let s = s.trim().strip_prefix('P')?;
    let (mut total, mut n, mut in_time) = (0u32, String::new(), false);
    for c in s.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' | '.' => n.push(c),
            u => {
                let v: f64 = n.parse().ok()?;
                n.clear();
                total += (v * match (u, in_time) {
                    ('D', _) => 86_400.0,
                    ('H', true) => 3600.0,
                    ('M', true) => 60.0,
                    ('S', true) => 1.0,
                    _ => return None,
                }) as u32;
            }
        }
    }
    Some(total)
}

/// Unisce i dati utili di tutti i blocchi JSON-LD della pagina.
pub fn extract(blocks: &[String]) -> Rich {
    let mut objs = Vec::new();
    for b in blocks {
        if let Ok(v) = serde_json::from_str::<Value>(b) {
            objects(&v, &mut objs);
        }
    }
    let mut r = Rich::default();
    for o in &objs {
        let t = types(o);
        let has = |name: &str| t.iter().any(|x| x == name);
        if let Some(agg) = o.get("aggregateRating") {
            if r.rating.is_none() {
                r.rating = num(agg.get("ratingValue")).map(|v| v as f32);
                r.best = num(agg.get("bestRating")).map(|v| v as f32);
                r.reviews = num(agg.get("reviewCount")).or_else(|| num(agg.get("ratingCount"))).map(|v| v as u32);
            }
        }
        if has("Recipe") {
            r.kind.get_or_insert("Ricetta".into());
            r.minutes = o.get("totalTime").and_then(|v| v.as_str()).and_then(iso_duration).map(|s| s / 60);
            r.servings = text(o.get("recipeYield"));
        } else if t.iter().any(|x| x.ends_with("Event")) {
            r.kind.get_or_insert("Evento".into());
            r.start = o.get("startDate").and_then(|v| v.as_str()).and_then(super::dates::parse_date_any);
            r.place = o.get("location").and_then(|l| text(l.get("name")).or_else(|| text(Some(l))));
        } else if has("Product") {
            r.kind.get_or_insert("Prodotto".into());
            let offer = o.get("offers").map(|x| if let Value::Array(a) = x { a.first().cloned().unwrap_or_default() } else { x.clone() });
            if let Some(off) = offer {
                let p = num(off.get("price")).or_else(|| num(off.get("lowPrice")));
                let cur = text(off.get("priceCurrency")).unwrap_or_default();
                r.price = p.map(|p| format!("{} {cur}", format!("{p:.2}").replace('.', ",")).trim().to_string());
            }
        } else if has("FAQPage") {
            for q in o.get("mainEntity").and_then(|m| m.as_array()).into_iter().flatten().take(3) {
                let ans = q.get("acceptedAnswer").and_then(|a| text(a.get("text")));
                if let (Some(qq), Some(a)) = (text(q.get("name")), ans) {
                    r.faq.push((qq, strip_tags(&a)));
                }
            }
        } else if has("VideoObject") {
            r.kind.get_or_insert("Video".into());
            r.video_thumb = text(o.get("thumbnailUrl"));
            r.video_secs = o.get("duration").and_then(|v| v.as_str()).and_then(iso_duration);
        }
    }
    r
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    super::extract::collapse(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ricetta_e_valutazione() {
        let b = r#"{"@context":"https://schema.org","@graph":[{"@type":"Recipe","name":"Carbonara","totalTime":"PT30M","recipeYield":"4 porzioni",
            "aggregateRating":{"@type":"AggregateRating","ratingValue":"4,6","reviewCount":128}}]}"#;
        let r = extract(&[b.to_string()]);
        assert_eq!(r.kind.as_deref(), Some("Ricetta"));
        assert_eq!(r.minutes, Some(30));
        assert_eq!(r.rating, Some(4.6));
        assert_eq!(r.reviews, Some(128));
    }

    #[test]
    fn faq_evento_prodotto() {
        let faq = r#"{"@type":"FAQPage","mainEntity":[{"@type":"Question","name":"Quanto costa?","acceptedAnswer":{"@type":"Answer","text":"<p>Dieci euro.</p>"}}]}"#;
        assert_eq!(extract(&[faq.into()]).faq, vec![("Quanto costa?".to_string(), "Dieci euro.".to_string())]);
        let ev = r#"[{"@type":"MusicEvent","startDate":"2026-12-20T21:00:00+01:00","location":{"@type":"Place","name":"Teatro alla Scala"}}]"#;
        let r = extract(&[ev.into()]);
        assert_eq!(r.place.as_deref(), Some("Teatro alla Scala"));
        assert!(r.start.is_some());
        let pr = r#"{"@type":"Product","offers":{"price":"19.9","priceCurrency":"EUR"}}"#;
        assert_eq!(extract(&[pr.into()]).price.as_deref(), Some("19,90 EUR"));
        assert!(extract(&["non è json".into()]).is_empty());
        assert_eq!(iso_duration("PT1H30M"), Some(5400));
    }
}
