// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Lettura di una lista di filtri in formato Adblock Plus (EasyPrivacy) e
//! riduzione alle sole regole che riguardano un dominio intero o un dominio con
//! un percorso: `||dominio^`, `||dominio/percorso`, `||dominio^*/file.js`.
//! Le altre (pezzi di indirizzo senza dominio, espressioni regolari, filtri
//! cosmetici, regole limitate a certi siti con `domain=`) non servono a contare
//! i tracker di una pagina e si scartano.

/// Opzioni che non cambiano il senso di una regola per noi: tipi di risorsa e
/// «terze parti» (contiamo solo le risorse di un altro sito comunque).
const OK_OPTIONS: &[&str] = &[
    "third-party", "3p", "script", "image", "ping", "xmlhttprequest", "subdocument", "stylesheet",
    "websocket", "media", "object", "font", "other", "important", "all",
];

/// Una regola ridotta: dominio e, se c'è, il resto del modello dopo il dominio.
#[derive(Debug, PartialEq)]
pub(crate) enum Rule {
    /// Tutto il dominio (e i sottodomini) è un tracker.
    Domain(String),
    /// Solo gli indirizzi del dominio il cui resto corrisponde al modello.
    Path(String, String),
    /// Eccezione: il dominio non è un tracker.
    Allow(String),
}

fn options_ok(opts: &str) -> bool {
    opts.split(',').all(|o| {
        let o = o.trim();
        let bare = o.strip_prefix('~').unwrap_or(o);
        // «~third-party» vuol dire «solo nello stesso sito»: non ci riguarda.
        OK_OPTIONS.contains(&bare) && !(o.starts_with('~') && matches!(bare, "third-party" | "3p"))
    })
}

fn is_domain_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_'
}

/// Una riga della lista, se è una regola utile.
pub(crate) fn parse_line(line: &str) -> Option<Rule> {
    let line = line.trim();
    let (allow, rest) = match line.strip_prefix("@@") {
        Some(r) => (true, r),
        None => (false, line),
    };
    let rest = rest.strip_prefix("||")?;
    let (pattern, opts) = match rest.rsplit_once('$') {
        Some((p, o)) => (p, Some(o)),
        None => (rest, None),
    };
    if opts.is_some_and(|o| !options_ok(o)) {
        return None;
    }
    let end = pattern.find(|c: char| !is_domain_char(c)).unwrap_or(pattern.len());
    let domain = pattern[..end].trim_matches('.').to_ascii_lowercase();
    if !domain.contains('.') || domain.contains("..") {
        return None;
    }
    let tail = &pattern[end..];
    if tail.is_empty() || tail == "^" || tail == "^|" {
        return Some(if allow { Rule::Allow(domain) } else { Rule::Domain(domain) });
    }
    // Le eccezioni su un solo percorso non servono: contiamo per dominio.
    if allow || !matches!(tail.chars().next(), Some('/' | '^' | '*' | '?' | ':')) {
        return None;
    }
    Some(Rule::Path(domain, tail.to_string()))
}

/// Le regole utili di tutta la lista, in forma compatta: una per riga,
/// `dominio`, `dominio<modello>` o `@@dominio`.
pub(crate) fn reduce(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .lines()
        .filter_map(parse_line)
        .map(|r| match r {
            Rule::Domain(d) => d,
            Rule::Path(d, p) => format!("{d}{p}"),
            Rule::Allow(d) => format!("@@{d}"),
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Il modello di una regola (dopo il dominio) applicato al resto dell'indirizzo:
/// `*` vale qualsiasi sequenza, `^` un separatore (o la fine), `|` finale la
/// fine dell'indirizzo; il resto alla lettera. Basta che corrisponda l'inizio.
pub(crate) fn pattern_matches(pattern: &str, rest: &str) -> bool {
    fn sep(c: u8) -> bool {
        !(c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b'%'))
    }
    fn go(p: &[u8], s: &[u8]) -> bool {
        match p.split_first() {
            None => true,
            Some((b'*', tail)) => (0..=s.len()).any(|i| go(tail, &s[i..])),
            Some((b'^', tail)) => match s.split_first() {
                None => go(tail, s),
                Some((c, st)) => sep(*c) && go(tail, st),
            },
            Some((b'|', [])) => s.is_empty(),
            Some((c, tail)) => s.first().is_some_and(|x| x.eq_ignore_ascii_case(c)) && go(tail, &s[1..]),
        }
    }
    // Modelli lunghi e indirizzi enormi: si limita il lavoro.
    pattern.len() <= 200 && go(pattern.as_bytes(), &rest.as_bytes()[..rest.len().min(2000)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regole_ridotte() {
        assert_eq!(parse_line("||google-analytics.com^$script,third-party,xmlhttprequest"), Some(Rule::Domain("google-analytics.com".into())));
        assert_eq!(parse_line("||clarity.ms^"), Some(Rule::Domain("clarity.ms".into())));
        assert_eq!(parse_line("||facebook.com/tr?"), Some(Rule::Path("facebook.com".into(), "/tr?".into())));
        assert_eq!(parse_line("||connect.facebook.net^*/fbds.js$third-party"), Some(Rule::Path("connect.facebook.net".into(), "^*/fbds.js".into())));
        assert_eq!(parse_line("@@||autocomplete.clearbit.com^$xmlhttprequest"), Some(Rule::Allow("autocomplete.clearbit.com".into())));
        // Limitate a certi siti, solo nello stesso sito, senza dominio, commenti: scartate.
        assert_eq!(parse_line("||bam.nr-data.net^$script,domain=kapwing.com"), None);
        assert_eq!(parse_line("@@||analytics.amplitude.com^$~third-party"), None);
        assert_eq!(parse_line("||esempio.it^$redirect=noop.js"), None);
        assert_eq!(parse_line("&action=js_stats"), None);
        assert_eq!(parse_line("! Title: EasyPrivacy"), None);
        assert_eq!(parse_line("/analytics.js"), None);
        assert_eq!(parse_line("||localhost^"), None);
        assert_eq!(parse_line("@@||esempio.it/percorso/"), None);
    }

    #[test]
    fn modelli() {
        assert!(pattern_matches("/tr?", "/tr?id=1&ev=PageView"));
        assert!(!pattern_matches("/tr?", "/tracking"));
        assert!(pattern_matches("^*/fbds.js", "/en_US/fbds.js"));
        assert!(!pattern_matches("^*/fbds.js", "/en_US/sdk.js"));
        assert!(pattern_matches("/pixel^", "/pixel"));
        assert!(pattern_matches("/pixel^", "/pixel?x=1"));
        assert!(!pattern_matches("/pixel^", "/pixels"));
        assert!(pattern_matches("/a.js|", "/a.js"));
        assert!(!pattern_matches("/a.js|", "/a.js?v=2"));
    }

    #[test]
    fn riduzione_della_lista() {
        let text = "[Adblock Plus 1.1]\n! commento\n||b.example^$third-party\n||a.example^\n||a.example^\n||c.example/px.gif\n@@||d.example^\n##.banner\n";
        assert_eq!(reduce(text), vec!["@@d.example", "a.example", "b.example", "c.example/px.gif"]);
    }
}
