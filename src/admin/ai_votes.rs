// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Scheda «Voti alla panoramica AI» nella pagina Valutazione: quanti «utile» e
//! «non utile», per modello, e le ultime risposte giudicate non utili con le
//! fonti citate, da cui si può aprire una ricerca nuova dell'insieme di prova.
//! I voti sono in data/ai-voti.jsonl (domanda, voto, ora, modello, fonti).

use crate::admin::format::{dec, int, time};
use crate::i18n::L;
use crate::web::esc;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

/// Voti letti al massimo (gli ultimi), perché il file cresce.
const MAX_VOTES: usize = 20_000;
/// Risposte «non utile» elencate.
const LIST: usize = 25;

#[derive(Deserialize)]
struct Vote {
    at: i64,
    q: String,
    up: bool,
    #[serde(default)]
    model: String,
    #[serde(default)]
    sources: Vec<String>,
}

fn load(data: &Path) -> Vec<Vote> {
    let Ok(text) = std::fs::read_to_string(data.join("ai-voti.jsonl")) else { return Vec::new() };
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(MAX_VOTES)..].iter().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// «12 su 20 (60%)»: voti utili sul totale.
fn share(l: L, up: usize, all: usize) -> String {
    if all == 0 {
        return "—".into();
    }
    l.f("admin.ai_votes.share", &[("up", &int(up as u64, l)), ("all", &int(all as u64, l)), ("pct", &dec(up as f64 * 100.0 / all as f64, 0, l))])
}

/// Nome del sito di una fonte (o «Mappe» per la scheda della mappa).
fn site(l: L, url: &str) -> String {
    if url.starts_with("/mappe") {
        return l.t("admin.ai_votes.map").to_string();
    }
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_else(|| url.to_string())
}

pub fn card(data: &Path, l: L) -> String {
    let t = |k: &str| l.t(&format!("admin.ai_votes.{k}"));
    let votes = load(data);
    if votes.is_empty() {
        return format!(r#"<section class="card wide"><h2>{}</h2><p class="sub">{}</p><p class="muted">{}</p></section>"#, t("title"), t("lead"), t("none"));
    }
    let now = chrono::Utc::now().timestamp();
    let recent: Vec<&Vote> = votes.iter().filter(|v| now - v.at < 30 * 86_400).collect();
    let ups = |vs: &[&Vote]| vs.iter().filter(|v| v.up).count();
    let all: Vec<&Vote> = votes.iter().collect();
    // Per modello (i voti più vecchi, senza modello, a parte).
    let mut by_model: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for v in &votes {
        let e = by_model.entry(if v.model.is_empty() { t("no_model").to_string() } else { v.model.clone() }).or_default();
        e.0 += 1;
        e.1 += usize::from(v.up);
    }
    let models: String = by_model
        .iter()
        .map(|(m, (n, up))| format!(r#"<tr><td>{}</td><td class="n">{}</td><td class="n">{}</td></tr>"#, esc(m), int(*n as u64, l), share(l, *up, *n)))
        .collect();
    let mut rows = String::new();
    for v in votes.iter().rev().filter(|v| !v.up).take(LIST) {
        let sources = if v.sources.is_empty() {
            format!(r#"<span class="muted">—</span>"#)
        } else {
            v.sources
                .iter()
                .map(|u| if u.starts_with("http") { format!(r#"<a href="{}" target="_blank" rel="noopener">{}</a>"#, esc(u), esc(&site(l, u))) } else { esc(&site(l, u)) })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let add = format!("{}?nuova={}#modifica", super::assess::PATH, url::form_urlencoded::byte_serialize(v.q.as_bytes()).collect::<String>());
        rows.push_str(&format!(
            r#"<tr><td class="nowrap">{}</td><td>{}</td><td>{}</td><td>{sources}</td><td><a class="btn" href="{}">{}</a></td></tr>"#,
            time(v.at, l),
            esc(&v.q),
            esc(if v.model.is_empty() { "—" } else { &v.model }),
            esc(&add),
            t("add"),
        ));
    }
    let list = if rows.is_empty() {
        format!(r#"<p class="muted">{}</p>"#, t("no_down"))
    } else {
        format!(
            r#"<div class="scroll"><table class="grid"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th></th></tr></thead><tbody>{rows}</tbody></table></div>"#,
            t("when"),
            t("question"),
            t("model"),
            t("sources")
        )
    };
    format!(
        r#"<section class="card wide" id="voti-ai"><h2>{}</h2><p class="sub">{}</p>
<dl class="kv"><dt>{}</dt><dd>{}</dd><dt>{}</dt><dd>{}</dd></dl>
<h3>{}</h3><table class="tbl"><thead><tr><th>{}</th><th class="n">{}</th><th class="n">{}</th></tr></thead><tbody>{models}</tbody></table>
<h3>{}</h3><p class="muted small">{}</p>{list}</section>"#,
        t("title"),
        t("lead"),
        t("all"),
        share(l, ups(&all), all.len()),
        t("recent"),
        share(l, ups(&recent), recent.len()),
        t("by_model"),
        t("model"),
        t("votes"),
        t("useful"),
        t("down_title"),
        t("down_hint"),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn voti_vecchi_e_nuovi() {
        let dir = std::env::temp_dir().join(format!("scandaglio-voti-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("ai-voti.jsonl"),
            "{\"at\":1,\"q\":\"vecchio\",\"up\":true}\n{\"at\":2,\"q\":\"bar vittoria\",\"up\":false,\"model\":\"openai · qwen\",\"sources\":[\"https://esempio.it/a\",\"/mappe#18/1/2\"]}\nrotta\n",
        )
        .unwrap();
        let v = super::load(&dir);
        assert_eq!(v.len(), 2);
        assert!(v[0].model.is_empty() && v[1].sources.len() == 2);
        let html = super::card(&dir, crate::i18n::L::get("it"));
        assert!(html.contains("bar vittoria") && html.contains("esempio.it") && html.contains("nuova=bar+vittoria"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
