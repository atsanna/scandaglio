// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Risultati attesi: un indirizzo esatto, l'inizio di un indirizzo o un sito
//! intero, con un voto da 1 a 3. Il confronto non bada alle piccole differenze
//! fra indirizzi: http o https, «www.» davanti, barra finale, frammento (#…),
//! lettere maiuscole nel nome del sito, caratteri scritti come %C3%A0.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Una pagina precisa.
    Url,
    /// Tutte le pagine il cui indirizzo comincia così.
    Prefix,
    /// Tutte le pagine del sito, sottodomini compresi.
    Host,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Host, Kind::Url, Kind::Prefix];

    /// Nome nel file delle valutazioni (e nei moduli).
    pub fn key(self) -> &'static str {
        match self {
            Kind::Url => "url",
            Kind::Prefix => "prefix",
            Kind::Host => "host",
        }
    }

    pub fn from_key(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.key() == s)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Expected {
    pub kind: Kind,
    pub value: String,
    /// 1 utile, 2 molto utile, 3 la risposta giusta.
    pub grade: u8,
}

/// Decodifica le sequenze %XX (i byte non validi in UTF-8 restano come sono).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Nome del sito senza «www.» e senza la porta, in minuscolo.
fn norm_host(h: &str) -> String {
    let h = h.trim().trim_end_matches('.').to_lowercase();
    let h = h.split(':').next().unwrap_or("");
    h.strip_prefix("www.").unwrap_or(h).to_string()
}

/// Forma confrontabile di un indirizzo: "sito/percorso?domanda", senza schema,
/// «www.», frammento e barre finali del percorso.
pub fn norm_url(u: &str) -> String {
    let u = u.trim();
    let u = u.split('#').next().unwrap_or("");
    let rest = match u.find("://") {
        Some(i) => &u[i + 3..],
        None => u,
    };
    let cut = rest.find(['/', '?']).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(cut);
    let (path, query) = match tail.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (tail, None),
    };
    let mut out = norm_host(host);
    out.push_str(percent_decode(path).trim_end_matches('/'));
    if let Some(q) = query.filter(|q| !q.is_empty()) {
        out.push('?');
        out.push_str(&percent_decode(q));
    }
    out
}

/// Il sito di una forma confrontabile (quello che viene prima di / o ?).
pub fn host_of(norm: &str) -> &str {
    norm.split(['/', '?']).next().unwrap_or("")
}

impl Expected {
    /// Il sito a cui appartiene il risultato atteso.
    /// Per i siti interi vale anche un indirizzo scritto per intero ("https://www.a.it/").
    pub fn host(&self) -> String {
        host_of(&norm_url(&self.value)).to_string()
    }

    /// L'indirizzo `url` di un risultato soddisfa questo risultato atteso?
    pub fn matches(&self, url: &str) -> bool {
        let got = norm_url(url);
        match self.kind {
            Kind::Url => got == norm_url(&self.value),
            Kind::Prefix => got.starts_with(&norm_url(&self.value)),
            Kind::Host => {
                let want = self.host();
                let host = host_of(&got);
                !want.is_empty() && (host == want || host.ends_with(&format!(".{want}")))
            }
        }
    }

    /// Descrizione breve: "host comune.cagliari.it", "url https://…".
    pub fn describe(&self) -> String {
        format!("{} {}", self.kind.key(), self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(kind: Kind, value: &str) -> Expected {
        Expected { kind, value: value.into(), grade: 3 }
    }

    #[test]
    fn indirizzi_confrontabili() {
        assert_eq!(norm_url("https://www.Esempio.IT/Pagina/#sopra"), "esempio.it/Pagina");
        assert_eq!(norm_url("http://esempio.it"), "esempio.it");
        assert_eq!(norm_url("esempio.it/"), "esempio.it");
        assert_eq!(norm_url("https://esempio.it:443/a/?x=1"), "esempio.it/a?x=1");
        assert_eq!(norm_url("https://it.wikipedia.org/wiki/Citt%C3%A0"), "it.wikipedia.org/wiki/Città");
        assert_eq!(norm_url("https://it.wikipedia.org/wiki/Città"), "it.wikipedia.org/wiki/Città");
        assert_eq!(norm_url("https://a.it/100%"), "a.it/100%");
        assert_eq!(host_of("a.it/b?c"), "a.it");
    }

    #[test]
    fn indirizzo_esatto() {
        let p = e(Kind::Url, "https://www.comune.cagliari.it/portale/");
        assert!(p.matches("http://comune.cagliari.it/portale"));
        assert!(p.matches("https://www.comune.cagliari.it/portale/#menu"));
        assert!(!p.matches("https://www.comune.cagliari.it/portale/servizi"));
        assert!(!p.matches("https://comune.cagliari.it/"));
    }

    #[test]
    fn inizio_dell_indirizzo() {
        let p = e(Kind::Prefix, "https://docs.python.org/3/");
        assert!(p.matches("https://docs.python.org/3/tutorial/index.html"));
        assert!(p.matches("http://docs.python.org/3"));
        assert!(!p.matches("https://docs.python.org/2/tutorial/"));
    }

    #[test]
    fn sito_intero() {
        let p = e(Kind::Host, "comune.cagliari.it");
        assert!(p.matches("https://www.comune.cagliari.it/portale/"));
        assert!(p.matches("https://servizi.comune.cagliari.it/x"));
        assert!(!p.matches("https://comune.cagliari.it.truffa.com/"));
        assert!(!p.matches("https://altrocomune.cagliari.it/"));
        assert!(e(Kind::Host, "www.python.org").matches("https://python.org/"));
        assert!(!e(Kind::Host, "").matches("https://python.org/"));
        assert_eq!(e(Kind::Url, "https://www.a.it/b").host(), "a.it");
        assert_eq!(e(Kind::Host, "WWW.A.IT").host(), "a.it");
        // Un sito scritto come indirizzo vale lo stesso.
        assert!(e(Kind::Host, "https://www.python.org/").matches("https://docs.python.org/3/"));
    }

    #[test]
    fn tipi_per_nome() {
        for k in Kind::ALL {
            assert_eq!(Kind::from_key(k.key()), Some(k));
        }
        assert_eq!(Kind::from_key("sito"), None);
    }
}
