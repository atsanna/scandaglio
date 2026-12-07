// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Decodifica dei byte di una pagina nel suo charset.

/// Decodifica i byte della pagina: charset dell'header, poi `<meta charset>`, poi UTF-8.
pub fn decode(bytes: &[u8], content_type: &str) -> String {
    let from_label = |label: &str| encoding_rs::Encoding::for_label(label.trim().as_bytes());
    let header = content_type
        .split(';')
        .find_map(|p| p.trim().strip_prefix("charset="))
        .map(|s| s.trim_matches(['"', '\'']))
        .and_then(from_label);
    let enc = header.or_else(|| {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_ascii_lowercase();
        let i = head.find("charset=")?;
        let rest = head[i + 8..].trim_start_matches(['"', '\'']);
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or(rest.len());
        from_label(&rest[..end])
    });
    let enc = enc.unwrap_or(encoding_rs::UTF_8);
    enc.decode(bytes).0.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodifica_latin1() {
        let bytes = b"<meta charset=\"iso-8859-1\"><p>citt\xe0</p>";
        assert!(decode(bytes, "text/html").contains("città"));
    }
}
