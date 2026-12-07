// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Normalizzazione degli URL: una sola forma per pagina, così il crawler non
//! scarica due volte la stessa cosa.

use url::Url;

const SKIP_EXT: &[&str] = &[
    ".jpg", ".jpeg", ".png", ".gif", ".webp", ".svg", ".ico", ".bmp", ".tif", ".tiff", ".avif",
    ".zip", ".gz", ".tgz", ".rar", ".7z", ".tar", ".bz2", ".xz", ".exe", ".msi", ".dmg",
    ".iso", ".apk", ".deb", ".rpm", ".mp3", ".mp4", ".m4a", ".avi", ".mov", ".mkv", ".webm",
    ".ogg", ".oga", ".ogv", ".wav", ".flac", ".css", ".js", ".json", ".xml", ".rss", ".atom",
    ".woff", ".woff2", ".ttf", ".eot", ".doc", ".xls", ".xlsx", ".ppt", ".pptx",
    ".ods", ".csv", ".txt", ".epub", ".mobi", ".djvu", ".torrent",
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
    // Niente indirizzi della rete interna (127.0.0.1, 192.168.x, localhost…): vedi netguard.
    if !crate::netguard::url_allowed(u) {
        return None;
    }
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

/// Codici di lingua che compaiono come sottodominio o primo pezzo del percorso.
/// Esclusi quelli che sono anche parole comuni (my, am, me, is, so, be…).
pub(crate) const LANG_CODES: &[&str] = &[
    "en", "it", "de", "fr", "es", "pt", "ru", "ja", "zh", "ar", "nl", "pl", "sv", "uk", "ko", "tr",
    "el", "he", "hi", "fa", "cs", "ro", "hu", "fi", "da", "nb", "id", "vi", "th", "ca", "bg", "hr",
    "sr", "sl", "sk", "lt", "lv", "et", "eu", "gl", "ms", "bn", "ta", "te", "ur", "sw", "af", "sq",
    "hy", "ka", "az", "kk", "uz", "mk", "ga", "cy", "eo", "la",
];

/// Stima la lingua di un sito dal suo indirizzo, prima di visitarlo.
pub fn guess_lang(u: &Url) -> Option<String> {
    let host = u.host_str()?.to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').collect();
    // it.wikipedia.org, fr.africanews.com
    if labels.len() >= 3 && LANG_CODES.contains(&labels[0]) {
        return Some(labels[0].to_string());
    }
    // esempio.com/de/..., esempio.com/pt-br/...
    if let Some(seg) = u.path_segments().and_then(|mut s| s.next()) {
        let seg = seg.to_ascii_lowercase();
        let code = seg.split(['-', '_']).next().unwrap_or("");
        if (seg.len() == 2 || seg.len() == 5) && LANG_CODES.contains(&code) {
            return Some(if code == "nb" { "no".into() } else { code.to_string() });
        }
    }
    let code = match *labels.last()? {
        "it" | "sm" => "it",
        "de" | "at" => "de",
        "fr" => "fr",
        "es" | "mx" | "ar" | "cl" | "co" | "pe" => "es",
        "pt" | "br" => "pt",
        "ru" | "by" => "ru",
        "jp" => "ja",
        "cn" | "tw" | "hk" => "zh",
        "kr" => "ko",
        "pl" => "pl",
        "nl" => "nl",
        "se" => "sv",
        "dk" => "da",
        "no" => "no",
        "fi" => "fi",
        "cz" => "cs",
        "gr" => "el",
        "tr" => "tr",
        "ro" => "ro",
        "hu" => "hu",
        "ua" => "uk",
        "il" => "he",
        "ir" => "fa",
        "vn" => "vi",
        "th" => "th",
        "id" => "id",
        "sk" => "sk",
        "bg" => "bg",
        "hr" => "hr",
        "si" => "sl",
        "rs" => "sr",
        "lt" => "lt",
        "lv" => "lv",
        "ee" => "et",
        "uk" | "us" | "au" | "nz" | "ie" | "gov" | "edu" => "en",
        _ => return None,
    };
    Some(code.to_string())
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
    fn lingua_dall_indirizzo() {
        let g = |s: &str| guess_lang(&Url::parse(s).unwrap());
        assert_eq!(g("https://it.wikipedia.org/wiki/Roma").as_deref(), Some("it"));
        assert_eq!(g("https://www.esempio.com/de-de/seite").as_deref(), Some("de"));
        assert_eq!(g("https://www.ansa.it/").as_deref(), Some("it"));
        assert_eq!(g("https://www.nhk.or.jp/").as_deref(), Some("ja"));
        assert_eq!(g("https://my.example.com/").as_deref(), None);
        assert_eq!(g("https://example.com/").as_deref(), None);
    }

    #[test]
    fn suffissi() {
        assert_eq!(host_suffixes("it.wikipedia.org"), vec!["it.wikipedia.org", "wikipedia.org"]);
    }
}
