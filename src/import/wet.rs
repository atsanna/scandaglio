// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Lettura in streaming dei file WET (WARC con il testo già estratto delle pagine).

use crate::text::iso3_to_2;
use anyhow::Result;
use std::io::{BufRead, BufReader, Read};

/// Una pagina di un file WET.
pub struct WetRecord {
    pub url: String,
    pub lang: String,
    pub text: String,
}

/// Legge i record di tipo "conversion" (testo delle pagine) da un WET.
pub fn read_wet<R: Read>(reader: R, mut each: impl FnMut(WetRecord) -> bool) -> Result<usize> {
    let mut r = BufReader::new(reader);
    let mut n = 0;
    loop {
        let (mut kind, mut url, mut lang, mut len) = (String::new(), String::new(), String::new(), 0usize);
        let mut line = String::new();
        // Intestazioni fino alla riga vuota.
        let mut started = false;
        loop {
            line.clear();
            if r.read_line(&mut line)? == 0 {
                return Ok(n);
            }
            let l = line.trim_end();
            if l.is_empty() {
                if started {
                    break;
                }
                continue;
            }
            started = true;
            if let Some((k, v)) = l.split_once(": ") {
                match k {
                    "WARC-Type" => kind = v.to_string(),
                    "WARC-Target-URI" => url = v.to_string(),
                    "WARC-Identified-Content-Language" => lang = v.split(',').next().unwrap_or("").to_string(),
                    "Content-Length" => len = v.trim().parse().unwrap_or(0),
                    _ => {}
                }
            }
        }
        let mut body = vec![0u8; len];
        r.read_exact(&mut body)?;
        if kind == "conversion" && !url.is_empty() {
            n += 1;
            if !each(WetRecord { url, lang: iso3_to_2(&lang).to_string(), text: String::from_utf8_lossy(&body).into_owned() }) {
                return Ok(n);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legge_un_wet() {
        let rec = |kind: &str, url: &str, text: &str| {
            format!("WARC/1.0\r\nWARC-Type: {kind}\r\nWARC-Target-URI: {url}\r\nWARC-Identified-Content-Language: ita,eng\r\nContent-Length: {}\r\n\r\n{text}\r\n\r\n", text.len())
        };
        let wet = rec("warcinfo", "", "info") + &rec("conversion", "https://a.it/x", "Titolo\nTesto della pagina");
        let mut got = vec![];
        read_wet(wet.as_bytes(), |r| {
            got.push((r.url, r.lang, r.text));
            true
        })
        .unwrap();
        assert_eq!(got, vec![("https://a.it/x".to_string(), "it".to_string(), "Titolo\nTesto della pagina".to_string())]);
    }
}
