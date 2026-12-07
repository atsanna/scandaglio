// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Perché un indirizzo non è entrato nell'archivio: codici salvati nella tabella
//! skips e mostrati (tradotti) dall'amministrazione. Formato: codice[:dettaglio].

use super::Crawler;
use crate::store::DbMsg;

/// La pagina chiede di non essere indicizzata (meta robots noindex).
pub(crate) const NOINDEX: &str = "noindex";
/// Testo troppo breve per essere utile.
pub(crate) const SHORT: &str = "short";
/// Limite di pagine (totale o per sito) raggiunto.
pub(crate) const LIMIT: &str = "limit";
/// Vietata da robots.txt.
pub(crate) const ROBOTS: &str = "robots";
/// Il sito non risponde (robots.txt non raggiungibile).
pub(crate) const UNREACHABLE: &str = "unreachable";
/// Non è una pagina HTML né un documento leggibile, o è troppo grande.
pub(crate) const NOT_HTML: &str = "not_html";
/// La stessa pagina è già arrivata da un altro indirizzo (reindirizzamento).
pub(crate) const DUPLICATE: &str = "duplicate";
/// La pagina dichiara un altro indirizzo come canonico, scaricato al suo posto.
pub(crate) const CANONICAL: &str = "canonical";
/// La pagina rimanda subito a un'altra (meta refresh).
pub(crate) const REFRESH: &str = "refresh";

/// Codice per una risposta HTTP diversa da 200.
pub(crate) fn http(status: u16) -> String {
    format!("http:{status}")
}

/// Codice per un errore di rete: dns, timeout, connect o altro.
pub(crate) fn network(err: &str) -> String {
    let e = err.to_lowercase();
    let kind = if e.contains("dns") || e.contains("resolve") || e.contains("lookup") {
        "dns"
    } else if e.contains("timed out") || e.contains("timeout") {
        "timeout"
    } else if e.contains("connect") {
        "connect"
    } else {
        "other"
    };
    format!("network:{kind}")
}

impl Crawler {
    /// Annota il motivo per cui l'indirizzo `id` non è stato archiviato.
    pub(crate) fn why(&self, id: i64, reason: impl Into<String>) {
        let _ = self.db.send(DbMsg::Reason { id, reason: reason.into() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codici() {
        assert_eq!(http(404), "http:404");
        assert_eq!(network("error sending request: dns error: failed to lookup address"), "network:dns");
        assert_eq!(network("operation timed out"), "network:timeout");
    }
}
