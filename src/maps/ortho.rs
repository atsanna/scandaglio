// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Ortofoto AGEA (foto aeree dei voli 2022–2024, 20 cm, CC BY 4.0): un archivio
//! per pacchetto, tiles/orto-<PAESE>.mbtiles, con tile WebP fino allo zoom 17.
//! Si preparano con tools/ortofoto.py (dalla copia nazionale di MindEarth su
//! source.coop) su una macchina con molti processori; il server le mostra sopra
//! le immagini satellitari, dove ci sono.

use std::path::{Path, PathBuf};

pub const ATTRIBUTION: &str = "Ortofoto © AGEA, voli 2022–2024, CC BY 4.0";

pub fn file(data: &Path, code: &str) -> PathBuf {
    super::packages::tiles_dir(data).join(format!("orto-{code}.mbtiles"))
}
