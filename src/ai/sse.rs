// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Lettura degli eventi in streaming (server-sent events) delle API dei
//! modelli: righe "data: …" separate da righe vuote, che arrivano a pezzi.

#[derive(Default)]
pub struct SseLines {
    buf: String,
}

impl SseLines {
    /// Aggiunge un pezzo ricevuto; restituisce i contenuti "data:" delle righe complete.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.buf.push_str(&String::from_utf8_lossy(chunk));
        let mut out = Vec::new();
        while let Some(i) = self.buf.find('\n') {
            let line: String = self.buf.drain(..=i).collect();
            let line = line.trim_end_matches(['\n', '\r']);
            if let Some(d) = line.strip_prefix("data:") {
                out.push(d.trim_start().to_string());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn righe_a_pezzi() {
        let mut s = SseLines::default();
        assert!(s.push(b"event: x\ndata: {\"a\"").is_empty());
        assert_eq!(s.push(b":1}\r\n\ndata: [DONE]\n"), vec!["{\"a\":1}".to_string(), "[DONE]".to_string()]);
    }
}
