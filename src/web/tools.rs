//! Barra Strumenti (periodo, lingua, alla lettera) e pannello Affina.

use super::layout::MORE_MENU;
use super::params::{Params, PERIODS};
use super::util::{esc, fmt_int, lang_label};
use crate::search::{Engine, Results};

/// Barra Strumenti: periodo, lingua, alla lettera.
pub(crate) fn tools_bar(p: &Params, e: &Engine, res: Option<&Results>) -> String {
    let q = p.q();
    let (t, lr, v) = (p.t(), p.lr(), p.verbatim());
    let mut h = String::from(r#"<nav class="tools" aria-label="Strumenti di ricerca">"#);

    let cur = PERIODS.iter().find(|(k, _, _)| Some(*k) == t).map(|(_, l, _)| *l).unwrap_or("Qualsiasi data");
    let s = e.stats();
    h.push_str(&format!(
        r#"<details class="dd{}"><summary>{cur}</summary><div class="menu"><a{} href="{}">Qualsiasi data</a>"#,
        if t.is_some() { " on" } else { "" },
        if t.is_none() { r#" class="on""# } else { "" },
        esc(&p.url(&q, None, lr, v))
    ));
    for (k, label, _) in PERIODS {
        h.push_str(&format!(
            r#"<a{} href="{}">{label}</a>"#,
            if Some(k) == t { r#" class="on""# } else { "" },
            esc(&p.url(&q, Some(k), lr, v))
        ));
    }
    h.push_str(&format!(
        r#"<p>Conta solo le pagine che dichiarano quando sono state pubblicate: {} su {}.</p></div></details>"#,
        fmt_int(s.dated),
        fmt_int(s.docs)
    ));

    let cur = lr.map(lang_label).unwrap_or_else(|| "Qualsiasi lingua".into());
    h.push_str(&format!(
        r#"<details class="dd{}"><summary>{}</summary><div class="menu"><a{} href="{}">Qualsiasi lingua</a>"#,
        if lr.is_some() { " on" } else { "" },
        esc(&cur),
        if lr.is_none() { r#" class="on""# } else { "" },
        esc(&p.url(&q, t, None, v))
    ));
    let mut langs: Vec<String> = res.map(|r| r.facet_langs.iter().map(|(l, _)| l.clone()).collect()).unwrap_or_default();
    for (l, _) in s.langs.iter().take(10) {
        if !l.is_empty() && !langs.contains(l) {
            langs.push(l.clone());
        }
    }
    if let Some(l) = lr {
        if !langs.iter().any(|x| x == l) {
            langs.insert(0, l.to_string());
        }
    }
    for l in langs.iter().take(12) {
        h.push_str(&format!(
            r#"<a{} href="{}">{}</a>"#,
            if Some(l.as_str()) == lr { r#" class="on""# } else { "" },
            esc(&p.url(&q, t, Some(l), v)),
            esc(&lang_label(l))
        ));
    }
    h.push_str("</div></details>");

    h.push_str(&format!(
        r#"<details class="dd{}"><summary>{}</summary><div class="menu"><a{} href="{}">Tutti i risultati</a><a{} href="{}">Alla lettera</a><p>Alla lettera cerca le parole esattamente come le scrivi: niente forme flesse, niente correzioni.</p></div></details>"#,
        if v { " on" } else { "" },
        if v { "Alla lettera" } else { "Tutti i risultati" },
        if !v { r#" class="on""# } else { "" },
        esc(&p.url(&q, t, lr, false)),
        if v { r#" class="on""# } else { "" },
        esc(&p.url(&q, t, lr, true))
    ));
    if t.is_some() || lr.is_some() || v {
        h.push_str(&format!(r#"<a class="clear" href="{}">Cancella</a>"#, esc(&p.url(&q, None, None, false))));
    }
    h.push_str(MORE_MENU);
    h.push_str("</nav>");
    h
}

/// Sostituisce (o aggiunge) un operatore `chiave:valore` nella query.
pub(crate) fn with_operator(q: &str, key: &str, value: &str) -> String {
    let prefix = format!("{key}:");
    let mut parts: Vec<&str> = q.split_whitespace().filter(|t| !t.starts_with(&prefix)).collect();
    let op = format!("{prefix}{value}");
    parts.push(&op);
    parts.join(" ")
}

pub(crate) fn without_operator(q: &str, key: &str) -> String {
    let prefix = format!("{key}:");
    q.split_whitespace().filter(|t| !t.starts_with(&prefix)).collect::<Vec<_>>().join(" ")
}

pub(crate) fn current_operator(q: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}:");
    q.split_whitespace().find_map(|t| t.strip_prefix(&prefix).map(|v| v.to_lowercase()))
}

pub(crate) fn facets_panel(p: &Params, res: &Results) -> String {
    let q = p.q();
    let langs_shown = res.facet_langs.len() >= 2 && p.lr().is_none();
    let sites_shown = res.facet_sites.len() >= 2 || current_operator(&q, "site").is_some();
    if !langs_shown && !sites_shown {
        return String::new();
    }
    let mut h = String::from(r#"<aside><div class="panel"><h2>Affina</h2>"#);
    if langs_shown {
        h.push_str(r#"<h3>Lingua</h3><div class="facet">"#);
        for (l, n) in &res.facet_langs {
            h.push_str(&format!(
                r#"<a href="{}">{}</a><span>{n}</span>"#,
                esc(&p.url(&q, p.t(), Some(l), p.verbatim())),
                esc(&lang_label(l))
            ));
        }
        h.push_str("</div>");
    }
    if sites_shown {
        let cur = current_operator(&q, "site");
        h.push_str(r#"<h3>Sito</h3><div class="facet">"#);
        if cur.is_some() {
            h.push_str(&format!(r#"<a href="{}">Tutti i siti</a><span></span>"#, esc(&p.same(&without_operator(&q, "site")))));
        }
        for (s, n) in &res.facet_sites {
            let on = cur.as_deref() == Some(s.as_str());
            h.push_str(&format!(
                r#"<a{} href="{}">{}</a><span>{n}</span>"#,
                if on { r#" class="on""# } else { "" },
                esc(&p.same(&with_operator(&q, "site", s))),
                esc(s.trim_start_matches("www."))
            ));
        }
        h.push_str("</div>");
    }
    h.push_str("</div></aside>");
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::util::{esc, fmt_int};

    #[test]
    fn operatori() {
        assert_eq!(with_operator("gatto lang:en", "lang", "it"), "gatto lang:it");
        assert_eq!(without_operator("gatto site:x.it", "site"), "gatto");
        assert_eq!(fmt_int(1234567), "1.234.567");
        assert_eq!(esc("<a href=\"x\">"), "&lt;a href=&quot;x&quot;&gt;");
    }
}
