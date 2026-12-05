//! Normalizzazione degli URL: una sola forma per pagina, così il crawler non
//! scarica due volte la stessa cosa.

use url::Url;

const SKIP_EXT: &[&str] = &[
    ".jpg", ".jpeg", ".png", ".gif", ".webp", ".svg", ".ico", ".bmp", ".tif", ".tiff", ".avif",
    ".pdf", ".zip", ".gz", ".tgz", ".rar", ".7z", ".tar", ".bz2", ".xz", ".exe", ".msi", ".dmg",
    ".iso", ".apk", ".deb", ".rpm", ".mp3", ".mp4", ".m4a", ".avi", ".mov", ".mkv", ".webm",
    ".ogg", ".oga", ".ogv", ".wav", ".flac", ".css", ".js", ".json", ".xml", ".rss", ".atom",
    ".woff", ".woff2", ".ttf", ".eot", ".doc", ".docx", ".xls", ".xlsx", ".ppt", ".pptx",
    ".odt", ".ods", ".csv", ".txt", ".epub", ".mobi", ".djvu", ".torrent",
];

fn is_tracking(k: &str) -> bool {
    k.starts_with("utm_")
        || matches!(
            k,
            "fbclid" | "gclid" | "dclid" | "msclkid" | "mc_cid" | "mc_eid" | "_ga" | "yclid"
                | "igshid" | "ref_src" | "_hsenc" | "_hsmi"
        )
}

/// Risolve `href` rispetto a `base` e lo normalizza. `None` se va scartato.
pub fn normalize(base: &Url, href: &str) -> Option<Url> {
    let href = href.trim();
    let lower = href.get(..11).unwrap_or(href).to_ascii_lowercase();
    if href.is_empty()
        || href.starts_with('#')
        || lower.starts_with("javascript:")
        || lower.starts_with("mailto:")
        || lower.starts_with("tel:")
        || lower.starts_with("data:")
    {
        return None;
    }
    let mut u = base.join(href).ok()?;
    clean(&mut u)?;
    Some(u)
}

/// Normalizza un URL già assoluto (per esempio un seme).
pub fn parse_abs(s: &str) -> Option<Url> {
    let mut u = Url::parse(s.trim()).ok()?;
    clean(&mut u)?;
    Some(u)
}

fn clean(u: &mut Url) -> Option<()> {
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    if !u.username().is_empty() || u.password().is_some() {
        return None;
    }
    u.host_str()?;
    u.set_fragment(None);
    if u.query().is_some() {
        let pairs: Vec<(String, String)> = u
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        let kept: Vec<&(String, String)> = pairs.iter().filter(|(k, _)| !is_tracking(k)).collect();
        if kept.is_empty() {
            u.set_query(None);
        } else if kept.len() != pairs.len() {
            let kept: Vec<(String, String)> = kept.into_iter().cloned().collect();
            u.query_pairs_mut().clear().extend_pairs(kept);
        }
    }
    let path = u.path().to_ascii_lowercase();
    if SKIP_EXT.iter().any(|e| path.ends_with(e)) {
        return None;
    }
    if u.as_str().len() > 400 {
        return None;
    }
    // Trappole tipiche: percorsi lunghissimi generati in automatico.
    if u.path_segments().map(|s| s.count()).unwrap_or(0) > 12 {
        return None;
    }
    Some(())
}

/// Chiave dell'host usata per le pause e i limiti per sito.
pub fn host_key(u: &Url) -> String {
    let h = u.host_str().unwrap_or("").to_ascii_lowercase();
    match u.port() {
        Some(p) => format!("{h}:{p}"),
        None => h,
    }
}

/// "www.esempio.it" → ["www.esempio.it", "esempio.it"] (senza il solo dominio di primo livello).
pub fn host_suffixes(host: &str) -> Vec<String> {
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return vec![host.to_string()];
    }
    (0..labels.len() - 1).map(|i| labels[i..].join(".")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizza() {
        let base = Url::parse("https://Esempio.IT/a/b.html").unwrap();
        assert_eq!(
            normalize(&base, "../c?utm_source=x#sez").unwrap().as_str(),
            "https://esempio.it/c"
        );
        assert_eq!(
            normalize(&base, "d?id=3&utm_medium=y").unwrap().as_str(),
            "https://esempio.it/a/d?id=3"
        );
        assert!(normalize(&base, "foto.JPG").is_none());
        assert!(normalize(&base, "mailto:a@b.c").is_none());
    }

    #[test]
    fn suffissi() {
        assert_eq!(host_suffixes("it.wikipedia.org"), vec!["it.wikipedia.org", "wikipedia.org"]);
    }
}
