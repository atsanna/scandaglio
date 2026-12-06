//! Lettura per il server web: tile da tiles.db e luoghi da places.db, con le
//! connessioni tenute aperte e riaperte quando il file cambia (nuova estrazione).

use super::places::{self, Place};
use anyhow::Result;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

struct Db {
    path: PathBuf,
    conn: Option<(SystemTime, Connection)>,
}

static TILES: Mutex<Option<Db>> = Mutex::new(None);
static PLACES: Mutex<Option<Db>> = Mutex::new(None);

/// Esegue `f` sulla connessione (sola lettura) al file `name` in data/mappe.
fn with<T>(slot: &Mutex<Option<Db>>, data: &Path, name: &str, f: impl FnOnce(&Connection) -> Result<T>) -> Result<Option<T>> {
    let path = super::dir(data).join(name);
    let Ok(mtime) = std::fs::metadata(&path).and_then(|m| m.modified()) else {
        return Ok(None);
    };
    let mut g = slot.lock().unwrap_or_else(|e| e.into_inner());
    let db = g.get_or_insert_with(|| Db { path: path.clone(), conn: None });
    if db.path != path || db.conn.as_ref().is_none_or(|(t, _)| *t != mtime) {
        let c = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        *db = Db { path, conn: Some((mtime, c)) };
    }
    let (_, c) = db.conn.as_ref().expect("connessione appena aperta");
    f(c).map(Some)
}

/// Una tile: (dati, compressa con gzip). None se l'archivio manca o non la contiene.
pub fn tile(data: &Path, z: u8, x: u32, y: u32) -> Result<Option<(Vec<u8>, bool)>> {
    Ok(with(&TILES, data, "tiles.db", |c| {
        let gz: Option<String> = c.query_row("SELECT value FROM meta WHERE key = 'tile_compression'", [], |r| r.get(0)).optional()?;
        let blob: Option<Vec<u8>> = c
            .prepare_cached("SELECT data FROM tiles JOIN contents ON contents.id = tiles.content WHERE z = ?1 AND x = ?2 AND y = ?3")?
            .query_row(rusqlite::params![z, x, y], |r| r.get(0))
            .optional()?;
        Ok(blob.map(|b| (b, gz.as_deref() == Some("2"))))
    })?
    .flatten())
}

/// Zoom massimo e area dell'archivio, per lo stile della mappa.
pub fn info(data: &Path) -> Option<(u8, String)> {
    with(&TILES, data, "tiles.db", |c| {
        let get = |k: &str| c.query_row("SELECT value FROM meta WHERE key = ?1", [k], |r| r.get::<_, String>(0)).optional();
        Ok((get("max_zoom")?.and_then(|v| v.parse().ok()).unwrap_or(15), get("area")?.unwrap_or_default()))
    })
    .ok()
    .flatten()
}

pub fn search(data: &Path, q: &str, country: &str, limit: usize) -> Result<Vec<Place>> {
    Ok(with(&PLACES, data, "places.db", |c| places::search(c, q, country, limit))?.unwrap_or_default())
}
