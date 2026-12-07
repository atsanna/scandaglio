// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Riquadro «Scheda grafica» della pagina Configurazione: schede riconosciute,
//! variante CUDA presente o no, e dove girerà il calcolo dei vettori.

use crate::gpu::{self, Plan};
use crate::i18n::L;
use crate::web::esc;

pub fn card(l: L) -> String {
    let t = |k: &str| l.t(&format!("admin.gpu.{k}"));
    let gpus = gpu::detect();
    let cuda = gpu::cuda_exe().is_some();
    let mut rows = String::new();
    for g in &gpus {
        rows.push_str(&format!(
            r#"<tr><td class="n">{}</td><td>{}</td><td class="n">{} / {} MB</td><td class="n">{}%</td></tr>"#,
            g.index,
            esc(&g.name),
            crate::web::fmt_int_l(g.free_mb, l),
            crate::web::fmt_int_l(g.total_mb, l),
            g.util
        ));
    }
    let list = if gpus.is_empty() {
        format!(r#"<p class="sub">{}</p>"#, t("none"))
    } else {
        format!(
            r#"<table class="grid"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>{rows}</tbody></table>"#,
            t("th_index"),
            t("th_name"),
            t("th_free"),
            t("th_util")
        )
    };
    let variant = if cuda { t("cuda_yes").to_string() } else { t("cuda_no").to_string() };
    let now = match gpu::plan(&gpus, cuda) {
        Plan::Gpu { index, name, batch } => l.f("admin.gpu.plan_gpu", &[("index", &index), ("name", &name), ("batch", &batch)]),
        Plan::Cpu { why } => l.f("admin.gpu.plan_cpu", &[("why", &t(why))]),
    };
    format!(
        r#"<section class="card wide gpucard"><h2>{}</h2>{list}<p class="sub">{}</p><p><strong>{}</strong></p><p class="sub">{}</p></section>"#,
        t("title"),
        esc(&variant),
        esc(&now),
        t("hint")
    )
}
