//! Funzioni di servizio per le pagine: escape, numeri e date in italiano, etichette.

use crate::search::Engine;
use crate::text::lang_name;

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

pub(crate) fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Numero intero con il separatore delle migliaia della lingua.
pub(crate) fn fmt_int_l(n: u64, l: crate::i18n::L) -> String {
    fmt_int(n).replace('.', l.t("num.thousands"))
}

pub(crate) fn fmt_int(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Intero con segno e separatore delle migliaia: -1234567 → "-1.234.567".
pub(crate) fn fmt_signed(n: i64) -> String {
    if n < 0 { format!("-{}", fmt_int(n.unsigned_abs())) } else { fmt_int(n as u64) }
}

pub(crate) const MONTHS: [&str; 12] = ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"];

/// "3 ore fa" per le date recenti, altrimenti "5 mar 2024".
pub(crate) fn fmt_date(ts: i64) -> String {
    use chrono::Datelike;
    let now = chrono::Utc::now().timestamp();
    let ago = now - ts;
    if (0..3600).contains(&ago) {
        let m = (ago / 60).max(1);
        return if m == 1 { "1 minuto fa".into() } else { format!("{m} minuti fa") };
    }
    if (0..86_400).contains(&ago) {
        let h = ago / 3600;
        return if h == 1 { "1 ora fa".into() } else { format!("{h} ore fa") };
    }
    if (0..7 * 86_400).contains(&ago) {
        let d = ago / 86_400;
        return if d == 1 { "1 giorno fa".into() } else { format!("{d} giorni fa") };
    }
    match chrono::DateTime::from_timestamp(ts, 0) {
        Some(d) => format!("{} {} {}", d.day(), MONTHS[d.month0() as usize], d.year()),
        None => String::new(),
    }
}

/// Monogramma colorato al posto della favicon (che andrebbe chiesta al sito).
pub(crate) fn monogram(host: &str) -> String {
    let name = host.trim_start_matches("www.");
    let initial = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    let hue = crate::text::fnv64(name) % 360;
    format!(r#"<span class="mono" style="--h:{hue}" aria-hidden="true">{}</span>"#, esc(&initial))
}

pub(crate) fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

pub(crate) fn lang_label(code: &str) -> String {
    let n = lang_name(code);
    if n == code { code.to_string() } else { format!("{} ({code})", capitalize(n)) }
}

pub(crate) fn lang_options(e: &Engine, selected: Option<&str>, any_label: &str) -> String {
    let mut o = format!(r#"<option value="">{}</option>"#, esc(any_label));
    for (l, n) in e.stats().langs.iter().filter(|(l, n)| !l.is_empty() && *n >= 3).take(40) {
        o.push_str(&format!(
            r#"<option value="{}"{}>{} · {} pagine</option>"#,
            esc(l),
            if Some(l.as_str()) == selected { " selected" } else { "" },
            esc(&lang_label(l)),
            fmt_int(*n as u64)
        ));
    }
    o
}
