//! Statistiche pubbliche dell'indice e guida alla ricerca.

use super::layout::{footer, page, simple_header};
use super::prefs::Prefs;
use super::util::{capitalize, enc, esc, fmt_int, lang_label};
use super::state::AppState;
use crate::text::lang_name;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Html;
use std::sync::Arc;

// ---------------------------------------------------------------- statistiche e guida

pub(crate) async fn stats(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Html<String> {
    let e = app.engine();
    let prefs = Prefs::from_headers(&headers);
    let s = e.stats();
    let max = s.langs.first().map(|(_, n)| *n).unwrap_or(1).max(1) as f64;
    let mut bars = String::new();
    for (i, (l, n)) in s.langs.iter().enumerate().take(40) {
        let name = if l.is_empty() { "non riconosciuta".to_string() } else { lang_label(l) };
        let pct = (*n as f64 / max * 100.0).max(0.6);
        let link = if l.is_empty() { esc(&name) } else { format!(r#"<a href="/search?q=lang:{}">{}</a>"#, enc(l), esc(&name)) };
        bars.push_str(&format!(
            r#"<div>{link}</div><div class="bar{}" style="width:{pct:.1}%"></div><div class="n">{}</div>"#,
            if i == 0 { " lead" } else { "" },
            fmt_int(*n as u64)
        ));
    }
    let rest = s.langs.len().saturating_sub(40);
    let rest_note = if rest > 0 { format!("<p>Altre {rest} lingue con meno pagine.</p>") } else { String::new() };
    let lead = s
        .langs
        .first()
        .map(|(l, n)| {
            let share = *n as f64 / s.docs.max(1) as f64 * 100.0;
            format!("{} copre il {:.0}% delle pagine", capitalize(lang_name(l)), share)
        })
        .unwrap_or_default();
    let body = format!(
        r#"{}<div class="wrap doc"><h1>{} pagine in {} lingue</h1>
<div class="figs"><div><b>{}</b><span>pagine indicizzate</span></div><div><b>{}</b><span>siti</span></div><div><b>{}</b><span>con data di pubblicazione</span></div><div><b>{}</b><span>parole nel vocabolario</span></div></div>
<h2>Pagine per lingua: {}</h2><div class="bars">{bars}</div>{rest_note}</div>{}"#,
        simple_header(),
        fmt_int(s.docs),
        s.langs.iter().filter(|(l, _)| !l.is_empty()).count(),
        fmt_int(s.docs),
        fmt_int(s.hosts as u64),
        fmt_int(s.dated),
        fmt_int(s.vocabulary as u64),
        esc(&lead),
        footer()
    );
    page("Statistiche · Scandaglio", &prefs, &body, "")
}

pub(crate) async fn help(headers: HeaderMap) -> Html<String> {
    let prefs = Prefs::from_headers(&headers);
    let rows = [
        ("gatto nero", "Pagine che contengono tutte le parole, in qualunque punto."),
        ("\"gatto nero\"", "La frase esatta."),
        ("gatto OR cane", "Almeno una delle parole (anche con |)."),
        ("gatto -cane", "Esclude le pagine che contengono «cane»."),
        ("gatto -site:esempio.it", "Esclude un sito."),
        ("\"il * di roma\"", "Frase con una parola qualsiasi al posto di *."),
        ("olimpiadi 2020..2024", "Uno qualsiasi dei numeri dell'intervallo."),
        ("define:entropia", "La frase che definisce la parola, dai primi risultati."),
        ("relazione filetype:pdf", "Solo documenti di un tipo (pdf, doc, html…)."),
        ("intitle:gatto", "La parola deve comparire nel titolo; intitle:\"gatto nero\" per una frase."),
        ("allintitle: gatto nero", "Tutte le parole che seguono nel titolo."),
        ("inurl:wiki", "La parola deve comparire nell'indirizzo (anche allinurl:)."),
        ("intext:gatto", "La parola deve comparire nel testo della pagina (anche allintext:)."),
        ("gatto site:wikipedia.org", "Solo pagine di un sito, sottodomini compresi."),
        ("gatto lang:it", "Solo pagine in una lingua, con il codice a due lettere (it, en, de, ja…)."),
        ("gatto after:2024-01-01", "Pubblicate da quella data in poi; vale anche after:2024 o after:2024-06."),
        ("gatto before:2025", "Pubblicate prima di quella data."),
    ];
    let mut dl = String::new();
    for (q, d) in rows {
        dl.push_str(&format!(r#"<dt><a href="/search?q={}">{}</a></dt><dd>{}</dd>"#, enc(q), esc(q), esc(d)));
    }
    let body = format!(
        r#"{}<div class="wrap doc"><h1>Come cercare</h1><dl class="ops">{dl}</dl>
<h2>Strumenti</h2>
<p>Sotto la casella di ricerca, nella pagina dei risultati: <b>data</b> (ultima ora, 24 ore, settimana, mese, anno), <b>lingua</b> e <b>alla lettera</b>, che cerca le parole esattamente come le scrivi, senza forme flesse né correzioni. Il filtro per data considera solo le pagine che dichiarano quando sono state pubblicate. Per combinare tutto con un modulo c'è la <a href="/avanzata">Ricerca avanzata</a>.</p>
<p>Il menu <b>⋮</b> accanto a ogni risultato offre la <b>copia cache</b> (il testo archiviato, con le parole cercate evidenziate), le <b>pagine simili</b> e gli altri risultati dello stesso sito. <b>Mi sento fortunato</b>, nella pagina iniziale, apre direttamente il primo risultato.</p>
<h2>Schede, significato, risposte</h2>
<p>Sotto la casella di ricerca si sceglie fra tutti i risultati, <b>Immagini</b>, <b>Notizie</b> (pagine degli ultimi 90 giorni, le più recenti prima) e <b>Video</b>. La <b>ricerca semantica</b> riordina i risultati anche secondo il significato e, se nessuna pagina contiene le parole cercate, propone pagine dal significato affine. In cima possono comparire calcoli e conversioni, la frase che risponde a una domanda, la scheda di Wikipedia e, se attivata da chi gestisce il motore, una risposta generata da IA con le fonti.</p>
<h2>Come sono ordinati i risultati</h2>
<p>Ogni pagina riceve un punteggio di pertinenza (BM25) separato per titolo, intestazioni, indirizzo, descrizione, testo e parole dei link che la citano: il titolo e i link pesano di più. Il punteggio è poi corretto dall'importanza della pagina nel grafo dei link (PageRank), dalla profondità dell'indirizzo e, se l'hai scelta nelle <a href="/impostazioni">Impostazioni</a>, dalla lingua da favorire. Ogni sito compare al massimo due volte in cima, così i risultati restano vari.</p>
<h2>Lingue</h2>
<p>Maiuscole e accenti non contano. Per 18 lingue la ricerca trova anche le forme flesse: «gatti» trova «gatto». Cinese e giapponese sono cercati per sequenze di ideogrammi. Se nessuna pagina contiene tutte le parole, compaiono quelle che ne contengono alcune; se una parola sembra scritta male, compare «Forse cercavi».</p>
</div>{}"#,
        simple_header(),
        footer()
    );
    page("Come cercare · Scandaglio", &prefs, &body, "")
}
