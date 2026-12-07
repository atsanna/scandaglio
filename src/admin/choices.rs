// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Valori ammessi per le opzioni della pagina Configurazione, per mostrarle come
//! menu a tendina: scelta singola, scelta multipla, o testo libero con suggerimenti.

use super::ui::lang_name;
use crate::i18n::L;
use crate::web::esc;

pub enum Choices {
    /// Un valore fra quelli elencati (valore, etichetta).
    One(Vec<(String, String)>),
    /// Più valori fra quelli elencati.
    Many(Vec<(String, String)>),
    /// Testo libero, con suggerimenti.
    Suggest(Vec<String>),
}

fn opts(l: L, key: &str, values: &[&str]) -> Vec<(String, String)> {
    values.iter().map(|v| (v.to_string(), l.try_t(&format!("admin.choice.{key}_{v}")).unwrap_or(v).to_string())).collect()
}

/// I valori ammessi per l'opzione `name` ("sezione.chiave"), se sono noti.
pub fn for_field(l: L, name: &str) -> Option<Choices> {
    Some(match name {
        "gpu.mode" => Choices::One(opts(l, "gpu_mode", &["auto", "gpu", "cpu"])),
        "gpu.device" => {
            let gpus = crate::gpu::detect();
            if gpus.is_empty() {
                return None;
            }
            Choices::One(gpus.iter().map(|g| (g.index.to_string(), format!("{} — {} ({} MB)", g.index, g.name, g.total_mb))).collect())
        }
        "ai.provider" => Choices::One(opts(l, "provider", &["anthropic", "openai"])),
        "ai.effort" => Choices::One(opts(l, "effort", &["low", "medium", "high", "xhigh", "max"])),
        "ai.model" => Choices::Suggest(["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5", "claude-fable-5-2"].map(String::from).to_vec()),
        // Reranker XLM-RoBERTa: il primo è piccolo e adatto al processore, gli altri più grandi (scheda grafica).
        "rerank.model" => Choices::Suggest(["cross-encoder/mmarco-mMiniLMv2-L12-H384-v1", "BAAI/bge-reranker-base", "BAAI/bge-reranker-v2-m3"].map(String::from).to_vec()),
        // Modelli immagini–testo SigLIP: il primo è il predefinito, il secondo un po' più veloce (immagini a 224 pixel), il terzo la prima versione multilingue.
        "images.model" => Choices::Suggest(["google/siglip2-base-patch16-256", "google/siglip2-base-patch16-224", "google/siglip-base-patch16-256-multilingual"].map(String::from).to_vec()),
        "images.min_logit" => Choices::One(["-10", "-9.5", "-9", "-8.5", "-8", "-7.5", "-7", "-6"].map(|v| (v.to_string(), v.to_string())).to_vec()),
        "images.weight" => Choices::One(["0", "0.25", "0.5", "0.75", "1", "1.5", "2", "3"].map(|v| (v.to_string(), v.to_string())).to_vec()),
        "images.batch" => Choices::One([1, 2, 4, 8, 16, 32].map(|n| (n.to_string(), n.to_string())).to_vec()),
        "images.retry_days" => Choices::One([1, 7, 14, 30, 60, 90, 180].map(|n| (n.to_string(), n.to_string())).to_vec()),
        "rerank.top_n" => Choices::One([10, 20, 30, 40, 50].map(|n| (n.to_string(), n.to_string())).to_vec()),
        "rerank.passage_tokens" => Choices::One([32, 48, 64, 96, 128, 192, 256].map(|n| (n.to_string(), n.to_string())).to_vec()),
        "rerank.batch" => Choices::One([5, 10, 15, 20, 30].map(|n| (n.to_string(), n.to_string())).to_vec()),
        // Penalità dei tracker: valori tipici; un valore scritto a mano resta scelto.
        "search.tracker_weight" => Choices::One(opts(l, "tracker_weight", &["0", "0.05", "0.1", "0.15", "0.25", "0.4", "0.6", "1"])),
        // Peso della qualità dei testi: valori tipici; un valore scritto a mano resta scelto.
        "search.quality_weight" => Choices::One(opts(l, "quality_weight", &["0", "0.1", "0.2", "0.3", "0.4", "0.6", "0.8", "1"])),
        "crawl.lang_model" => Choices::One(opts(l, "lang_model", &crate::text::langid::MODES)),
        // Soglia di fastText: valori tipici; un valore scritto a mano resta scelto.
        "crawl.lang_min_prob" => Choices::One(["0.3", "0.4", "0.5", "0.6", "0.7", "0.8", "0.9"].map(|v| (v.to_string(), v.to_string())).to_vec()),
        "crawl.tracker_list" => Choices::Suggest(["https://easylist.to/easylist/easyprivacy.txt", "https://secure.fanboy.co.nz/easyprivacy.txt"].map(String::from).to_vec()),
        // Profilo predefinito: nessuno o uno di quelli di data/profili.toml.
        "profiles.default" => {
            let mut v = vec![(String::new(), l.t("tools.profile_none").to_string())];
            let list = crate::profiles::store::load(&crate::config::current().data).unwrap_or_default();
            v.extend(list.iter().map(|p| (p.key.clone(), format!("{} ({})", p.label(l.code()), p.key))));
            Choices::One(v)
        }
        "ui.home_effect" => Choices::One(crate::web::EFFECTS.iter().map(|v| (v.to_string(), l.t(&format!("settings.fx_{v}")).to_string())).collect()),
        "ui.lang" => Choices::One(crate::i18n::available().into_iter().map(|(c, n)| (c.to_string(), format!("{n} ({c})"))).collect()),
        "crawl.favor_langs" => {
            let mut v: Vec<(String, String)> = crate::urlnorm::LANG_CODES.iter().map(|c| (c.to_string(), format!("{} ({c})", lang_name(l, c)))).collect();
            v.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
            Choices::Many(v)
        }
        "maps.max_zoom" => Choices::One((10..=15).map(|z| (z.to_string(), z.to_string())).collect()),
        "maps.update_days" => Choices::One([7, 14, 30, 60, 90, 180, 365].iter().map(|d| (d.to_string(), format!("{d}"))).collect()),
        "maps.shadow_3d" => Choices::One((0..=20).map(|i| (i * 5).to_string()).map(|v| (v.clone(), format!("{v}%"))).collect()),
        "maps.tilt_3d" => Choices::One((3..=16).map(|i| (i * 5).to_string()).map(|v| (v.clone(), format!("{v}°"))).collect()),
        "maps.max_pitch" => Choices::One((6..=17).map(|i| (i * 5).to_string()).map(|v| (v.clone(), format!("{v}°"))).collect()),
        "maps.terrain_max_zoom" => Choices::One((8..=13).map(|z| (z.to_string(), z.to_string())).collect()),
        "maps.world_max_zoom" => Choices::One((0..=8).map(|z| (z.to_string(), z.to_string())).collect()),
        n if n.starts_with("schedule.") && n.ends_with("_at") => {
            let mut v = vec![(String::new(), l.t("admin.schedule.off").to_string())];
            v.extend((0..48).map(|i| format!("{:02}:{:02}", i / 2, (i % 2) * 30)).map(|t| (t.clone(), t)));
            Choices::One(v)
        }
        n if n.starts_with("schedule.") && n.ends_with("_days") => Choices::Many(opts(l, "day", &super::schedule::DAYS)),
        "schedule.timezone" => Choices::Suggest(["Europe/Rome", "Europe/London", "Europe/Paris", "Europe/Berlin", "Europe/Madrid", "Europe/Lisbon", "UTC"].map(String::from).to_vec()),
        "maps.packages" => Choices::Many(
            crate::maps::packages::CATALOG.iter().map(|p| (p.code.to_string(), format!("{} ({})", l.t(&format!("country.{}", p.code)), p.code))).collect(),
        ),
        _ => return None,
    })
}

/// Il controllo HTML per l'opzione, col valore attuale selezionato.
pub fn render(name: &str, value: &str, c: &Choices) -> String {
    let name = esc(name);
    match c {
        Choices::One(list) => {
            let mut h = format!(r#"<select name="{name}" id="{name}">"#);
            if !list.iter().any(|(v, _)| v == value) {
                h.push_str(&format!(r#"<option value="{0}" selected>{0}</option>"#, esc(value)));
            }
            for (v, label) in list {
                h.push_str(&format!(r#"<option value="{}"{}>{}</option>"#, esc(v), if v == value { " selected" } else { "" }, esc(label)));
            }
            h + "</select>"
        }
        Choices::Many(list) => {
            let chosen: Vec<&str> = value.lines().map(str::trim).collect();
            // Il campo nascosto fa arrivare l'opzione anche senza nessuna scelta (lista vuota).
            let mut h = format!(r#"<input type="hidden" name="{name}" value=""><select name="{name}" id="{name}" multiple size="8">"#);
            // Valori scritti a mano nel file e non in elenco: restano scelti.
            for v in chosen.iter().filter(|c| !c.is_empty() && !list.iter().any(|(x, _)| x == *c)) {
                h.push_str(&format!(r#"<option value="{0}" selected>{0}</option>"#, esc(v)));
            }
            for (v, label) in list {
                h.push_str(&format!(r#"<option value="{}"{}>{}</option>"#, esc(v), if chosen.contains(&v.as_str()) { " selected" } else { "" }, esc(label)));
            }
            h + "</select>"
        }
        Choices::Suggest(list) => {
            let mut h = format!(r#"<input type="text" name="{name}" id="{name}" value="{}" list="{name}-list" spellcheck="false"><datalist id="{name}-list">"#, esc(value));
            for v in list {
                h.push_str(&format!(r#"<option value="{}">"#, esc(v)));
            }
            h + "</datalist>"
        }
    }
}
