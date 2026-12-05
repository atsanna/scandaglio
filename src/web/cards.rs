//! Schede sopra e accanto ai risultati: risposta immediata, snippet in
//! evidenza, scheda informativa.

use super::params::Params;
use super::tools::facets_panel;
use super::util::{esc, lang_label};
use crate::search::Results;

/// Risposta immediata: calcolo, conversione, ora in una città.
pub(crate) fn answer_card(res: &Results) -> String {
    let Some(a) = &res.answer else { return String::new() };
    let detail = if a.detail.is_empty() { String::new() } else { format!(r#"<p class="ad">{}</p>"#, esc(&a.detail)) };
    format!(
        r#"<section class="answer" aria-label="Risposta"><p class="aq">{}</p><p class="ar">{}</p>{detail}</section>"#,
        esc(&a.question),
        esc(&a.result)
    )
}

/// La frase dei primi risultati che risponde alla domanda.
pub(crate) fn featured_card(res: &Results) -> String {
    let Some(f) = &res.featured else { return String::new() };
    format!(
        r#"<section class="featured" aria-label="Snippet in evidenza"><p class="ft">{}</p><a class="fs" href="{}"><span class="host">{}</span><span class="ftitle">{}</span></a></section>"#,
        f.html,
        esc(&f.url),
        esc(f.host.trim_start_matches("www.")),
        esc(&f.title)
    )
}

/// Scheda informativa da Wikipedia.
fn knowledge_panel(res: &Results) -> String {
    let Some(p) = &res.panel else { return String::new() };
    let mut others = String::new();
    for (lang, url) in &p.others {
        others.push_str(&format!(r#"<a href="{}" title="{}">{}</a>"#, esc(url), esc(&lang_label(lang)), esc(lang)));
    }
    let others = if others.is_empty() { String::new() } else { format!(r#"<p class="kl">Altre lingue: {others}</p>"#) };
    format!(
        r#"<div class="kpanel" lang="{}"><h2>{}</h2><p>{}</p><p class="ksrc"><a href="{}">Wikipedia ({})</a></p>{others}</div>"#,
        esc(&p.lang),
        esc(&p.title),
        esc(&p.summary),
        esc(&p.url),
        esc(&p.lang)
    )
}

/// Colonna a destra: scheda informativa e pannello Affina.
pub(crate) fn aside(p: &Params, res: &Results) -> String {
    let inner = knowledge_panel(res) + &facets_panel(p, res);
    if inner.is_empty() { String::new() } else { format!("<aside>{inner}</aside>") }
}
