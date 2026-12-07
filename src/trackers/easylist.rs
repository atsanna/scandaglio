// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Reading of a filter list in Adblock Plus format (EasyPrivacy) and
//! reduction to only the rules about a whole domain or a domain with a path:
//! `||domain^`, `||domain/path`, `||domain^*/file.js`.
//! The others (address fragments without a domain, regular expressions,
//! cosmetic filters, rules limited to certain sites with `domain=`) are of no
//! use for counting the trackers of a page and are discarded.

/// Options that do not change the meaning of a rule for us: resource types and
/// "third-party" (we only count resources from another site anyway).
const OK_OPTIONS: &[&str] = &[
    "third-party", "3p", "script", "image", "ping", "xmlhttprequest", "subdocument", "stylesheet",
    "websocket", "media", "object", "font", "other", "important", "all",
];

/// A reduced rule: domain and, if present, the rest of the pattern after the domain.
#[derive(Debug, PartialEq)]
pub(crate) enum Rule {
    /// The whole domain (and its subdomains) is a tracker.
    Domain(String),
    /// Only the addresses of the domain whose rest matches the pattern.
    Path(String, String),
    /// Exception: the domain is not a tracker.
    Allow(String),
}

fn options_ok(opts: &str) -> bool {
    opts.split(',').all(|o| {
        let o = o.trim();
        let bare = o.strip_prefix('~').unwrap_or(o);
        // "~third-party" means "only on the same site": not our concern.
        OK_OPTIONS.contains(&bare) && !(o.starts_with('~') && matches!(bare, "third-party" | "3p"))
    })
}

fn is_domain_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_'
}

/// A line of the list, if it is a useful rule.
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
    // Exceptions on a single path are not needed: we count by domain.
    if allow || !matches!(tail.chars().next(), Some('/' | '^' | '*' | '?' | ':')) {
        return None;
    }
    Some(Rule::Path(domain, tail.to_string()))
}

/// The useful rules of the whole list, in compact form: one per line,
/// `domain`, `domain<pattern>` or `@@domain`.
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

/// The pattern of a rule (after the domain) applied to the rest of the address:
/// `*` matches any sequence, `^` a separator (or the end), a trailing `|` the
/// end of the address; everything else literally. Matching the start is enough.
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
    // Long patterns and huge addresses: the work is capped.
    pattern.len() <= 200 && go(pattern.as_bytes(), &rest.as_bytes()[..rest.len().min(2000)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduced_rules() {
        assert_eq!(parse_line("||google-analytics.com^$script,third-party,xmlhttprequest"), Some(Rule::Domain("google-analytics.com".into())));
        assert_eq!(parse_line("||clarity.ms^"), Some(Rule::Domain("clarity.ms".into())));
        assert_eq!(parse_line("||facebook.com/tr?"), Some(Rule::Path("facebook.com".into(), "/tr?".into())));
        assert_eq!(parse_line("||connect.facebook.net^*/fbds.js$third-party"), Some(Rule::Path("connect.facebook.net".into(), "^*/fbds.js".into())));
        assert_eq!(parse_line("@@||autocomplete.clearbit.com^$xmlhttprequest"), Some(Rule::Allow("autocomplete.clearbit.com".into())));
        // Limited to certain sites, same site only, no domain, comments: discarded.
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
    fn patterns() {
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
    fn list_reduction() {
        let text = "[Adblock Plus 1.1]\n! commento\n||b.example^$third-party\n||a.example^\n||a.example^\n||c.example/px.gif\n@@||d.example^\n##.banner\n";
        assert_eq!(reduce(text), vec!["@@d.example", "a.example", "b.example", "c.example/px.gif"]);
    }
}
