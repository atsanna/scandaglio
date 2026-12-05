//! Pagina dei lavori: quelli in corso, i pulsanti per avviarne, la cronologia.

use super::{now, Running, Then};
use crate::admin::layout::{flash, fmt_duration, fmt_time, shell, token_field};
use crate::admin::AdminState;
use crate::web::esc;
use axum::extract::{Query, State};
use axum::response::Html;
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Arc;

/// "12.345 domini, aggiornata il …" oppure "Lista non ancora scaricata".
fn safesearch_status(data: &std::path::Path) -> String {
    let path = data.join(crate::index::safesearch::LIST);
    let Ok(meta) = std::fs::metadata(&path) else { return "Lista non ancora scaricata".into() };
    let lines = std::fs::read_to_string(&path).map(|t| t.lines().count()).unwrap_or(0);
    let when = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    format!("{} domini, aggiornata il {}", crate::web::fmt_int(lines as u64), fmt_time(when))
}

/// Ultime righe di un registro.
fn tail(path: &PathBuf, lines: usize) -> String {
    let text = std::fs::read(path).map(|b| String::from_utf8_lossy(&b[b.len().saturating_sub(64 * 1024)..]).into_owned());
    let text = text.unwrap_or_default();
    let v: Vec<&str> = text.lines().collect();
    v[v.len().saturating_sub(lines)..].join("\n")
}

#[derive(Deserialize, Default)]
pub struct PageParams {
    ok: Option<String>,
    err: Option<String>,
}

/// Riquadro di un lavoro in corso, con il registro e il pulsante per fermarlo.
fn running_card(state: &AdminState, r: &Running, lane: &str) -> String {
    format!(
        r#"<section class="card wide"><h2>In corso: {}</h2><p class="sub">Avviato {} · da {} · processo {}{}</p>
<form method="post" action="/lavori/ferma">{}<input type="hidden" name="lane" value="{lane}"><button class="btn danger" type="submit">Ferma</button></form>
<pre class="log">{}</pre></section>"#,
        esc(&r.label),
        fmt_time(r.started),
        fmt_duration(now() - r.started),
        r.child.id(),
        match r.then {
            Then::Index => " · poi ricostruisce l'indice",
            Then::Vectors => " · poi calcola i vettori semantici",
            Then::Nothing => "",
        },
        token_field(state),
        esc(&tail(&r.log, 40))
    )
}

/// Pulsanti per avviare i lavori della corsia principale.
fn start_cards(state: &AdminState) -> String {
    let cfg = crate::config::current();
    format!(
        r#"<div class="cards"><section class="card"><h2>Avvia un crawl</h2>
<form class="stack-form" method="post" action="/lavori/avvia">{tok}<input type="hidden" name="kind" value="crawl">
<label for="max_pages">Pagine da archiviare in tutto (vuoto = {max}, come in configurazione)</label><input id="max_pages" name="max_pages" type="number" min="1" max="100000000" placeholder="{max}">
<label for="favor">Lingue da favorire (vuoto = come in configurazione)</label><input id="favor" name="favor" type="text" placeholder="it, fr">
<label class="check"><input type="checkbox" name="then_index" value="1" checked> Poi ricostruisci l'indice</label>
<button class="btn primary" type="submit">Avvia il crawl</button></form>
<p class="sub">Il crawl riprende da dove era rimasto. Le segnalazioni approvate vengono visitate per prime.</p></section>
<section class="card"><h2>Importa da Common Crawl</h2><p class="sub">Fino a {files} file WET della raccolta {coll} (circa 18.000 pagine e 60 MB l'uno), saltando quelli già importati, nel limite di {max} pagine e con la quota per lingua. Opzioni nella sezione Import della configurazione.</p>
<form method="post" action="/lavori/avvia">{tok}<input type="hidden" name="kind" value="importa"><label class="check"><input type="checkbox" name="then_index" value="1" checked> Poi ricostruisci l'indice</label><button class="btn primary" type="submit">Avvia l'import</button></form></section>
<section class="card"><h2>Ricostruisci l'indice</h2><p class="sub">Rilegge l'archivio a blocchi e ricostruisce l'indice da zero; poi calcola i vettori semantici delle pagine nuove. Il server pubblico carica il nuovo indice da solo, entro 5 secondi dalla fine.</p>
<form method="post" action="/lavori/avvia">{tok}<input type="hidden" name="kind" value="index"><button class="btn primary" type="submit">Ricostruisci l'indice</button></form></section>
<section class="card"><h2>Lista SafeSearch</h2><p class="sub">{safe}. Scarica la lista UT1 dei siti per adulti (Università di Tolosa); vale dalla prossima ricostruzione dell'indice.</p>
<form method="post" action="/lavori/avvia">{tok}<input type="hidden" name="kind" value="liste"><button class="btn" type="submit">Aggiorna la lista</button></form></section></div>"#,
        tok = token_field(state),
        max = crate::web::fmt_int(cfg.crawl.max_pages as u64),
        files = cfg.import.max_files,
        coll = if cfg.import.collection.is_empty() { "più recente".to_string() } else { esc(&cfg.import.collection) },
        safe = safesearch_status(&state.ctx.data)
    )
}

/// Corsia in background: stato dei vettori semantici.
fn vectors_card(state: &AdminState) -> String {
    let path = state.ctx.data.join(crate::semantic::vectors::FILE);
    let have = std::fs::metadata(&path).map(|m| m.len().saturating_sub(8) / (20 + crate::semantic::embed::DIM as u64)).unwrap_or(0);
    let docs = state.engine().map(|e| e.stats().docs).unwrap_or(0);
    let model = crate::semantic::download::is_present(&state.ctx.data);
    let action = if !model {
        "Modello non scaricato: da riga di comando <code>scandaglio modello</code>.".to_string()
    } else {
        format!(r#"<form method="post" action="/lavori/avvia">{}<input type="hidden" name="kind" value="vettori"><button class="btn" type="submit">Calcola i vettori mancanti</button></form>"#, token_field(state))
    };
    format!(
        r#"<section class="card wide"><h2>Vettori semantici</h2><p class="sub">{} vettori per {} pagine indicizzate. Si calcolano in background, a bassa priorità, dopo ogni indicizzazione: solo le pagine nuove o cambiate. I progressi si salvano ogni 20 minuti e il server li usa subito.</p>{action}</section>"#,
        crate::web::fmt_int(have),
        crate::web::fmt_int(docs as u64)
    )
}

pub async fn page(State(state): State<Arc<AdminState>>, Query(p): Query<PageParams>) -> Html<String> {
    let mut jobs = state.jobs.lock().unwrap();
    jobs.poll(&state.ctx);
    let mut h = format!("<h1>Crawl e indice</h1>{}", flash(p.ok.as_deref(), p.err.as_deref()));
    let refresh = (jobs.main.is_some() || jobs.background.is_some()).then_some(5);
    match &jobs.main {
        Some(r) => h.push_str(&running_card(&state, r, "main")),
        None => h.push_str(&start_cards(&state)),
    }
    match &jobs.background {
        Some(r) => h.push_str(&running_card(&state, r, "bg")),
        None => h.push_str(&vectors_card(&state)),
    }
    if !jobs.history.is_empty() {
        let mut rows = String::new();
        for f in &jobs.history {
            rows.push_str(&format!(
                r#"<tr><td>{}</td><td>{}</td><td>{}</td><td><span class="st st-{}">{}</span></td></tr>"#,
                esc(&f.label),
                fmt_time(f.started),
                fmt_duration(f.ended - f.started),
                if f.ok { "finito" } else { "errore" },
                if f.ok { "riuscito" } else { "non riuscito" }
            ));
        }
        let last = &jobs.history[0];
        h.push_str(&format!(
            r#"<section class="card wide"><h2>Lavori di questa sessione</h2><div class="scroll"><table class="grid"><thead><tr><th>Lavoro</th><th>Avvio</th><th>Durata</th><th>Esito</th></tr></thead><tbody>{rows}</tbody></table></div>
<h3>Ultime righe del registro: {}</h3><pre class="log">{}</pre></section>"#,
            esc(&last.label),
            esc(&tail(&last.log, 25))
        ));
    }
    shell("Crawl e indice", "/lavori", &h, refresh)
}

