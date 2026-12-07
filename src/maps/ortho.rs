// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! AGEA orthophotos (aerial photos from the 2022–2024 flights, 20 cm, CC BY 4.0):
//! one archive per package, tiles/orto-<COUNTRY>.mbtiles, with WebP tiles up to
//! zoom 17. They are prepared with tools/ortofoto.py (from MindEarth's national
//! copy on source.coop) on a machine with many cores; the server shows them on
//! top of the satellite imagery, where available.

use std::path::{Path, PathBuf};

pub const ATTRIBUTION: &str = "Orthophotos © AGEA, flights 2022–2024, CC BY 4.0";

pub fn file(data: &Path, code: &str) -> PathBuf {
    super::packages::tiles_dir(data).join(format!("orto-{code}.mbtiles"))
}
