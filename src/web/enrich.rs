//! Arricchimenti dei risultati: riga dei dati strutturati, sitelink,
//! «Le persone hanno chiesto anche».

use super::util::{esc, fmt_date};
use crate::parse::Rich;
use crate::search::{Question, Sitelink};

fn stars(rating: f32, best: f32) -> String {
    let five = (rating / best.max(1.0) * 5.0).clamp(0.0, 5.0);
    let full = five.round() as usize;
    format!(r#"<span class="stars" aria-hidden="true">{}{}</span>"#, "★".repeat(full), "☆".repeat(5 - full))
}

/// "★★★★☆ 4,6 · 128 recensioni · Ricetta · 30 min".
pub(crate) fn rich_line(r: &Rich) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(v) = r.rating {
        let best = r.best.unwrap_or(5.0);
        let n = r.reviews.map(|n| format!(" · {} recensioni", crate::web::fmt_int(n as u64))).unwrap_or_default();
        parts.push(format!(
            r#"{} <span title="valutazione">{}</span>{n}"#,
            stars(v, best),
            format!("{v:.1}").replace('.', ",")
        ));
    }
    if let Some(k) = &r.kind {
        parts.push(esc(k));
    }
    if let Some(m) = r.minutes.filter(|m| *m > 0) {
        parts.push(if m >= 60 { format!("{} h {} min", m / 60, m % 60) } else { format!("{m} min") });
    }
    if let Some(s) = &r.servings {
        parts.push(esc(s));
    }
    if let Some(t) = r.start {
        parts.push(fmt_date(t));
    }
    if let Some(p) = &r.place {
        parts.push(esc(p));
    }
    if let Some(p) = &r.price {
        parts.push(esc(p));
    }
    if let Some(s) = r.video_secs.filter(|s| *s > 0) {
        parts.push(format!("{}:{:02}", s / 60, s % 60));
    }
    let mut h = if parts.is_empty() { String::new() } else { format!(r#"<p class="rich">{}</p>"#, parts.join(" · ")) };
    if !r.faq.is_empty() {
        h.push_str(r#"<div class="faq">"#);
        for (q, a) in &r.faq {
            h.push_str(&format!("<details><summary>{}</summary><p>{}</p></details>", esc(q), esc(a)));
        }
        h.push_str("</div>");
    }
    h
}

pub(crate) fn sitelinks_block(links: &[Sitelink], target: &str) -> String {
    if links.is_empty() {
        return String::new();
    }
    let items: String = links
        .iter()
        .map(|l| format!(r#"<a href="{}"{target}>{}</a>"#, esc(&l.url), esc(if l.title.is_empty() { &l.url } else { &l.title })))
        .collect();
    format!(r#"<nav class="sitelinks" aria-label="Altre pagine del sito">{items}</nav>"#)
}

pub(crate) fn questions_block(qs: &[Question], target: &str) -> String {
    if qs.is_empty() {
        return String::new();
    }
    let mut h = String::from(r#"<section class="paa"><h2>Le persone hanno chiesto anche</h2>"#);
    for q in qs {
        h.push_str(&format!(
            r#"<details><summary>{}</summary><p>{}</p><a href="{}"{target}><span class="host">{}</span> {}</a></details>"#,
            esc(&q.question),
            esc(&q.answer),
            esc(&q.url),
            esc(q.host.trim_start_matches("www.")),
            esc(&q.title)
        ));
    }
    h.push_str("</section>");
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riga_arricchita() {
        let r = Rich { rating: Some(4.6), reviews: Some(128), kind: Some("Ricetta".into()), minutes: Some(90), ..Default::default() };
        let h = rich_line(&r);
        assert!(h.contains("★★★★★") && h.contains("4,6") && h.contains("128 recensioni") && h.contains("1 h 30 min"));
    }
}
