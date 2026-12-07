// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Italian addresses of earlier versions, redirected to the English ones.
//!
//! Pages, forms and map tiles moved to English paths (/impostazioni became
//! /settings, /mappe became /maps…). Bookmarks, links from other sites and
//! pages still open in a browser keep working: an old address answers with a
//! 308 redirect, which keeps the method and the body, so a form posted from an
//! old page still reaches its handler.

use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

/// Old public paths and their new names, longest first within each prefix.
pub const PUBLIC: &[(&str, &str)] = &[
    ("/licenza.txt", "/license.txt"),
    ("/licenza", "/license"),
    ("/fortunato", "/lucky"),
    ("/avanzata/cerca", "/advanced/search"),
    ("/avanzata", "/advanced"),
    ("/impostazioni/salva", "/settings/save"),
    ("/impostazioni/aspetto", "/settings/look"),
    ("/impostazioni", "/settings"),
    ("/aiuto", "/help"),
    ("/ai/voto", "/ai/vote"),
    ("/modalita-ai", "/ai-mode"),
    ("/siti-simili", "/similar-sites"),
    ("/segnala", "/report"),
    ("/mappe/cerca", "/maps/search"),
    ("/mappe/vicino", "/maps/near"),
    ("/mappe/stile.json", "/maps/style.json"),
    ("/mappe/orto", "/maps/ortho"),
    ("/mappe", "/maps"),
    ("/meteo", "/weather"),
    ("/offline-cerca", "/offline-search"),
];

/// Old administration paths (relative to its base) and their new names.
pub const ADMIN: &[(&str, &str)] = &[
    ("/siti", "/sites"),
    ("/sito/riscarica", "/site/refetch"),
    ("/sito", "/site"),
    ("/pesi/elimina", "/weights/delete"),
    ("/pesi", "/weights"),
    ("/segnalazioni/stato", "/suggestions/status"),
    ("/segnalazioni", "/suggestions"),
    ("/pulizia", "/cleanup"),
    ("/scorciatoie/elimina", "/bangs/delete"),
    ("/scorciatoie", "/bangs"),
    ("/profili/elimina", "/profiles/delete"),
    ("/profili/valuta", "/profiles/evaluate"),
    ("/profili", "/profiles"),
    ("/valutazione/avvia", "/evaluation/start"),
    ("/valutazione/salva", "/evaluation/save"),
    ("/valutazione/elimina", "/evaluation/delete"),
    ("/valutazione", "/evaluation"),
    ("/configurazione", "/config"),
    ("/lavori/avvia", "/jobs/start"),
    ("/lavori/ferma", "/jobs/stop"),
    ("/lavori/mappe", "/jobs/maps"),
    ("/lavori/kiwix/catalogo", "/jobs/kiwix/catalog"),
    ("/lavori/backup/verifica", "/jobs/backup/verify"),
    ("/lavori/backup/ripristina", "/jobs/backup/restore"),
    ("/lavori/pianificazione", "/jobs/schedule"),
    ("/lavori", "/jobs"),
    ("/lingua", "/lang"),
    ("/accesso", "/login"),
    ("/esci", "/logout"),
];

/// The new path for an old one, if `path` starts with an old name (whole segments only).
pub fn rename(table: &[(&str, &str)], path: &str) -> Option<String> {
    table.iter().find_map(|(old, new)| {
        let rest = path.strip_prefix(old)?;
        (rest.is_empty() || rest.starts_with('/')).then(|| format!("{new}{rest}"))
    })
}

/// A 308 redirect to the new address (with the same query), if `uri` is an old one.
/// `base` is prepended to the target (the administration's prefix, "" for the public site).
pub fn redirect(table: &[(&str, &str)], uri: &Uri, base: &str) -> Option<Response> {
    let new = rename(table, uri.path())?;
    let target = match uri.query() {
        Some(q) => format!("{base}{new}?{q}"),
        None => format!("{base}{new}"),
    };
    Some((StatusCode::PERMANENT_REDIRECT, [(header::LOCATION, target)]).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_whole_segments() {
        assert_eq!(rename(PUBLIC, "/impostazioni").as_deref(), Some("/settings"));
        assert_eq!(rename(PUBLIC, "/impostazioni/salva").as_deref(), Some("/settings/save"));
        assert_eq!(rename(PUBLIC, "/mappe/tile/3/4/5").as_deref(), Some("/maps/tile/3/4/5"));
        assert_eq!(rename(PUBLIC, "/mappe/orto/3/4/5").as_deref(), Some("/maps/ortho/3/4/5"));
        assert_eq!(rename(PUBLIC, "/offline-cerca/wiki").as_deref(), Some("/offline-search/wiki"));
        assert_eq!(rename(PUBLIC, "/licenza.txt").as_deref(), Some("/license.txt"));
        assert_eq!(rename(PUBLIC, "/mappeX"), None);
        assert_eq!(rename(PUBLIC, "/search"), None);
        assert_eq!(rename(ADMIN, "/lavori/backup/verifica").as_deref(), Some("/jobs/backup/verify"));
        assert_eq!(rename(ADMIN, "/lavori/kiwix/offline").as_deref(), Some("/jobs/kiwix/offline"));
        assert_eq!(rename(ADMIN, "/sito").as_deref(), Some("/site"));
        assert_eq!(rename(ADMIN, "/siti").as_deref(), Some("/sites"));
    }

    #[test]
    fn keeps_query_and_base() {
        let uri: Uri = "/aiuto?hl=en".parse().unwrap();
        let r = redirect(PUBLIC, &uri, "").unwrap();
        assert_eq!(r.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(r.headers()[header::LOCATION], "/help?hl=en");
        let uri: Uri = "/lavori".parse().unwrap();
        let r = redirect(ADMIN, &uri, "/admin").unwrap();
        assert_eq!(r.headers()[header::LOCATION], "/admin/jobs");
    }
}
