// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Testo della risposta AI → HTML sicuro, nello stile di una panoramica:
//! paragrafi, elenchi puntati e numerati, **grassetto**, e citazioni [n]
//! raggruppate in un'etichetta col nome del sito ("wikipedia.org +2").
//! Tutto il testo viene prima escapato: dal modello non passa nessun tag.

use crate::web::esc;

/// Una fonte citabile: indirizzo e nome del sito da mostrare.
pub struct Cite<'a> {
    pub url: &'a str,
    pub site: &'a str,
}

/// Sostituisce **testo** con <strong>testo</strong> (su testo già escapato).
fn bold(s: &str) -> String {
    let parts: Vec<&str> = s.split("**").collect();
    if parts.len() < 3 {
        return s.to_string();
    }
    let mut out = String::new();
    for (i, p) in parts.iter().enumerate() {
        let closing_exists = i + 1 < parts.len();
        if i % 2 == 1 && closing_exists {
            out.push_str("<strong>");
            out.push_str(p);
            out.push_str("</strong>");
        } else if i % 2 == 1 {
            out.push_str("**");
            out.push_str(p);
        } else {
            out.push_str(p);
        }
    }
    out
}

/// Citazioni consecutive [1][3] → un'etichetta che porta alla prima fonte.
fn cites(s: &str, sources: &[Cite]) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find('[') {
        out.push_str(&rest[..start]);
        let mut nums = Vec::new();
        let mut tail = &rest[start..];
        while let Some(inner) = tail.strip_prefix('[') {
            let Some(end) = inner.find(']') else { break };
            let Ok(n) = inner[..end].trim().parse::<usize>() else { break };
            if n == 0 || n > sources.len() {
                break;
            }
            if !nums.contains(&n) {
                nums.push(n);
            }
            tail = inner[end + 1..].trim_start_matches(' ');
            if !tail.starts_with('[') {
                break;
            }
        }
        if nums.is_empty() {
            out.push('[');
            rest = &rest[start + 1..];
            continue;
        }
        let first = &sources[nums[0] - 1];
        let more = if nums.len() > 1 { format!(" +{}", nums.len() - 1) } else { String::new() };
        let all: Vec<&str> = nums.iter().map(|n| sources[n - 1].site).collect();
        out.push_str(&format!(
            r#" <a class="cite" href="{}" title="{}" rel="noopener"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M10 14a5 5 0 0 0 7 0l3-3a5 5 0 0 0-7-7l-1 1M14 10a5 5 0 0 0-7 0l-3 3a5 5 0 0 0 7 7l1-1"/></svg>{}{more}</a>"#,
            esc(first.url),
            esc(&all.join(", ")),
            esc(first.site)
        ));
        rest = tail;
    }
    out.push_str(rest);
    out
}

fn inline(line: &str, sources: &[Cite]) -> String {
    cites(&bold(&esc(line)), sources)
}

/// Il testo del modello in HTML.
pub fn render(text: &str, sources: &[Cite]) -> String {
    let mut out = String::new();
    let mut list: Option<&str> = None;
    let mut para: Vec<String> = Vec::new();
    let flush_para = |out: &mut String, para: &mut Vec<String>| {
        if !para.is_empty() {
            out.push_str(&format!("<p>{}</p>", para.join(" ")));
            para.clear();
        }
    };
    for raw in text.lines() {
        let line = raw.trim();
        let bullet = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).or_else(|| line.strip_prefix("• "));
        let numbered = line.split_once(". ").filter(|(n, _)| !n.is_empty() && n.len() <= 2 && n.chars().all(|c| c.is_ascii_digit())).map(|(_, t)| t);
        let item = bullet.map(|t| ("ul", t)).or(numbered.map(|t| ("ol", t)));
        match item {
            Some((kind, t)) => {
                flush_para(&mut out, &mut para);
                if list != Some(kind) {
                    if let Some(k) = list {
                        out.push_str(&format!("</{k}>"));
                    }
                    out.push_str(&format!("<{kind}>"));
                    list = Some(kind);
                }
                out.push_str(&format!("<li>{}</li>", inline(t, sources)));
            }
            None => {
                if let Some(k) = list.take() {
                    out.push_str(&format!("</{k}>"));
                }
                if line.is_empty() {
                    flush_para(&mut out, &mut para);
                } else {
                    let l = line.trim_start_matches('#').trim();
                    para.push(inline(l, sources));
                }
            }
        }
    }
    if let Some(k) = list {
        out.push_str(&format!("</{k}>"));
    }
    flush_para(&mut out, &mut para);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panoramica() {
        let src = [Cite { url: "https://a.it/x", site: "a.it" }, Cite { url: "https://b.org", site: "b.org" }];
        let h = render("Esistono due profili:\n\n- **Mario** (sviluppatore) [1][2]\n- **Anna** <b>x</b> [2]\n\nFine [9].", &src);
        assert!(h.starts_with("<p>Esistono due profili:</p><ul><li><strong>Mario</strong>"), "{h}");
        assert!(h.contains(r#"href="https://a.it/x""#) && h.contains("a.it +1</a>"));
        assert!(h.contains("&lt;b&gt;x&lt;/b&gt;") && h.contains("b.org</a></li></ul>"));
        assert!(h.ends_with("<p>Fine [9].</p>"));
        assert_eq!(render("1. uno\n2. due", &src), "<ol><li>uno</li><li>due</li></ol>");
    }
}
