// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Scheda «Qualità dei testi» della Panoramica: quante pagine hanno il
//! punteggio del classificatore, la mediana e le pagine per fascia.

use super::format::{dec, factor, int};
use super::layout::bar_row;
use crate::i18n::L;

/// La scheda; `stats` = (pagine col punteggio, mediana, pagine per fascia), `docs` le pagine
/// indicizzate, `langs` le mediane delle lingue principali che ne hanno una loro.
pub fn card(l: L, stats: Option<(usize, f32, [u64; 5])>, docs: u64, langs: &[(String, f32)]) -> String {
    let title = l.t("admin.overview.quality_title");
    let Some((n, median, bands)) = stats else {
        return format!(r#"<section class="card"><h2>{title}</h2><p class="sub">{}</p></section>"#, l.t("admin.overview.quality_none"));
    };
    let max = bands.iter().copied().max().unwrap_or(1).max(1);
    let lead = bands.iter().position(|b| *b == max).unwrap_or(0);
    let bars: String = bands.iter().enumerate().map(|(i, b)| bar_row(l, l.t(&format!("admin.overview.quality_band{i}")), *b, max, i == lead)).collect();
    let weight = crate::config::current().search.quality_weight;
    let per_lang = if langs.is_empty() {
        String::new()
    } else {
        let list: Vec<String> = langs.iter().map(|(c, m)| format!("{} {}", crate::web::esc(c), dec(*m as f64, 2, l))).collect();
        format!(r#"<p class="sub">{}</p>"#, l.f("admin.overview.quality_langs", &[("list", &list.join(" · "))]))
    };
    format!(
        r#"<section class="card"><h2>{title}</h2><p class="sub">{} {}</p><div class="bars">{bars}</div>{per_lang}</section>"#,
        l.f("admin.overview.quality_sub", &[("n", &int(n as u64, l)), ("docs", &int(docs.max(n as u64), l)), ("median", &dec(median as f64, 2, l))]),
        l.f("admin.overview.quality_weight", &[("w", &factor(weight as f64, l))]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheda() {
        let l = L::get("it");
        assert!(card(l, None, 10, &[]).contains(l.t("admin.overview.quality_none")));
        let html = card(l, Some((6, 1.5, [1, 3, 1, 1, 0])), 8, &[("en".into(), 1.25)]);
        assert!(html.contains(l.t("admin.overview.quality_band1")) && html.contains("1,50") && html.contains("en 1,25"), "{html}");
    }
}
