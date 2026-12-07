// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Testo delle pagine letto dall'archivio del crawler (crawl.db). L'indice
//! cerca nel testo e nei titoli interni ma non li conserva: estratti, risposte
//! in evidenza, reranker, copia cache, fonti della panoramica AI, get_page
//! dell'MCP e vettori li leggono da qui, poche pagine per volta e con una query
//! sola. Gli indici costruiti prima conservano ancora il testo: lì si legge
//! dall'indice come una volta (vedi `text_stored`).

use anyhow::Result;
use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tantivy::schema::Schema;

/// Connessioni libere tenute da parte fra una ricerca e l'altra.
const MAX_IDLE: usize = 8;

/// Testo di una pagina archiviata.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct PageText {
    /// Titoli interni della pagina, separati da « · ».
    pub headings: String,
    pub body: String,
    /// Quando è stata scaricata (secondi Unix).
    pub fetched: i64,
}

/// Vero se l'indice conserva ancora il testo delle pagine (indici costruiti
/// prima che il testo restasse solo nell'archivio).
pub fn text_stored(schema: &Schema) -> bool {
    schema.get_field("body").map(|f| schema.get_field_entry(f).is_stored()).unwrap_or(false)
}

/// Archivio aperto in sola lettura, con le connessioni riusate fra le
/// richieste: ognuna tiene le sue query già preparate.
pub struct Archive {
    path: PathBuf,
    pool: Mutex<Vec<Connection>>,
}

impl Archive {
    /// Archivio della cartella dei dati; si apre alla prima lettura.
    pub fn new(data: &Path) -> Self {
        Archive { path: data.join("crawl.db"), pool: Mutex::new(Vec::new()) }
    }

    fn take(&self) -> Result<Option<Connection>> {
        if let Some(c) = self.pool.lock().unwrap_or_else(|e| e.into_inner()).pop() {
            return Ok(Some(c));
        }
        if !self.path.exists() {
            return Ok(None);
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI;
        let c = Connection::open_with_flags(&self.path, flags)?;
        // Il crawler o l'aggiornamento dell'indice possono scrivere nello stesso momento.
        c.busy_timeout(Duration::from_secs(5))?;
        Ok(Some(c))
    }

    fn give_back(&self, c: Connection) {
        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        if pool.len() < MAX_IDLE {
            pool.push(c);
        }
    }

    /// Testi di più pagine (id dell'archivio) con una query sola. Le pagine che
    /// l'archivio non ha più mancano dal risultato; senza archivio, nessuna.
    pub fn texts(&self, ids: &[u64]) -> Result<HashMap<u64, PageText>> {
        let mut out = HashMap::with_capacity(ids.len());
        if ids.is_empty() {
            return Ok(out);
        }
        let Some(c) = self.take()? else { return Ok(out) };
        let res = (|| -> Result<()> {
            let mut st = c.prepare_cached(
                "SELECT url_id, headings, body, body_z, fetched_at FROM pages
                 WHERE url_id IN (SELECT value FROM json_each(?1))",
            )?;
            let mut rows = st.query([serde_json::to_string(ids)?])?;
            while let Some(r) = rows.next()? {
                let id: i64 = r.get(0)?;
                let body = crate::store::unpack(r.get(2)?, r.get(3)?);
                out.insert(id as u64, PageText { headings: r.get(1)?, body, fetched: r.get(4)? });
            }
            Ok(())
        })();
        // Una connessione che ha dato errore si chiude: la prossima si riapre.
        if res.is_ok() {
            self.give_back(c);
        }
        res.map(|_| out)
    }

    /// Testo di una pagina, se l'archivio ce l'ha.
    pub fn text(&self, id: u64) -> Result<Option<PageText>> {
        Ok(self.texts(&[id])?.remove(&id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn testi_dall_archivio() {
        let dir = std::env::temp_dir().join(format!("scandaglio-pagetext-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Senza archivio: nessun testo, nessun errore.
        let a = Archive::new(&dir);
        assert!(a.texts(&[1, 2]).unwrap().is_empty());
        let c = crate::store::open(&dir.join("crawl.db")).unwrap();
        // Una pagina col testo compresso, una di un archivio vecchio col testo in chiaro.
        c.execute(
            "INSERT INTO pages(url_id, final_url, title, description, headings, body, lang, simhash, http_status, fetched_at, body_z)
             VALUES (1, 'https://a.it/', 'A', '', 'Uno · Due', '', 'it', 0, 200, 11, ?1)",
            [crate::store::pack("testo compresso\nseconda riga")],
        )
        .unwrap();
        c.execute(
            "INSERT INTO pages(url_id, final_url, title, description, headings, body, lang, simhash, http_status, fetched_at)
             VALUES (2, 'https://b.it/', 'B', '', '', 'testo in chiaro', 'it', 0, 200, 22)",
            [],
        )
        .unwrap();
        drop(c);
        let a = Archive::new(&dir);
        let t = a.texts(&[1, 2, 3]).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(t[&1], PageText { headings: "Uno · Due".into(), body: "testo compresso\nseconda riga".into(), fetched: 11 });
        assert_eq!(t[&2].body, "testo in chiaro");
        // La connessione torna da parte e si riusa.
        assert_eq!(a.text(2).unwrap().unwrap().fetched, 22);
        assert_eq!(a.pool.lock().unwrap().len(), 1);
        assert!(a.text(3).unwrap().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
