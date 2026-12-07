// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Map packages: one per country, with the area (for the tiles) and the GeoNames
//! files (for the places). The low-zoom world is always present (tiles/world.db);
//! each downloaded package is tiles/<CODE>.db. The view and the place search are
//! limited to the downloaded packages.

use super::extract::Area;
use std::path::{Path, PathBuf};

pub struct Package {
    pub code: &'static str,
    /// West, south, east, north in degrees.
    pub bbox: [f64; 4],
    /// GeoNames files: the country and the microstates it contains.
    pub geonames: &'static [&'static str],
    /// Geofabrik OpenStreetMap extract, for the addresses (region/country).
    pub geofabrik: &'static str,
}

const fn p(code: &'static str, bbox: [f64; 4], geonames: &'static [&'static str], geofabrik: &'static str) -> Package {
    Package { code, bbox, geonames, geofabrik }
}

pub const CATALOG: &[Package] = &[
    p("IT", [6.6, 35.4, 18.6, 47.1], &["IT", "SM", "VA"], "europe/italy"),
    p("FR", [-5.2, 41.3, 9.6, 51.1], &["FR", "MC"], "europe/france"),
    p("ES", [-9.4, 35.9, 4.4, 43.8], &["ES", "AD", "GI"], "europe/spain"),
    p("PT", [-9.6, 36.9, -6.1, 42.2], &["PT"], "europe/portugal"),
    p("DE", [5.8, 47.2, 15.1, 55.1], &["DE"], "europe/germany"),
    p("CH", [5.9, 45.8, 10.5, 47.9], &["CH", "LI"], "europe/switzerland"),
    p("AT", [9.5, 46.3, 17.2, 49.1], &["AT"], "europe/austria"),
    p("SI", [13.3, 45.4, 16.7, 46.9], &["SI"], "europe/slovenia"),
    p("HR", [13.4, 42.3, 19.5, 46.6], &["HR"], "europe/croatia"),
    p("MT", [14.1, 35.7, 14.7, 36.1], &["MT"], "europe/malta"),
    p("GR", [19.3, 34.7, 29.7, 41.8], &["GR"], "europe/greece"),
    p("GB", [-8.7, 49.8, 1.8, 60.9], &["GB", "IM", "JE", "GG"], "europe/united-kingdom"),
    p("IE", [-10.7, 51.4, -5.9, 55.5], &["IE"], "europe/ireland-and-northern-ireland"),
    p("NL", [3.3, 50.7, 7.3, 53.6], &["NL"], "europe/netherlands"),
    p("BE", [2.5, 49.4, 6.5, 51.6], &["BE"], "europe/belgium"),
    p("LU", [5.7, 49.4, 6.6, 50.2], &["LU"], "europe/luxembourg"),
    p("DK", [8.0, 54.5, 15.3, 57.8], &["DK"], "europe/denmark"),
    p("SE", [10.9, 55.3, 24.2, 69.1], &["SE"], "europe/sweden"),
    p("NO", [4.5, 57.9, 31.2, 71.2], &["NO"], "europe/norway"),
    p("FI", [20.5, 59.7, 31.6, 70.1], &["FI", "AX"], "europe/finland"),
    p("PL", [14.1, 49.0, 24.2, 54.9], &["PL"], "europe/poland"),
    p("CZ", [12.0, 48.5, 18.9, 51.1], &["CZ"], "europe/czech-republic"),
    p("SK", [16.8, 47.7, 22.6, 49.6], &["SK"], "europe/slovakia"),
    p("HU", [16.1, 45.7, 22.9, 48.6], &["HU"], "europe/hungary"),
    p("RO", [20.2, 43.6, 29.8, 48.3], &["RO"], "europe/romania"),
    p("BG", [22.3, 41.2, 28.7, 44.3], &["BG"], "europe/bulgaria"),
    p("AL", [19.2, 39.6, 21.1, 42.7], &["AL"], "europe/albania"),
    p("ME", [18.4, 41.8, 20.4, 43.6], &["ME"], "europe/montenegro"),
    p("BA", [15.7, 42.5, 19.7, 45.3], &["BA"], "europe/bosnia-herzegovina"),
    p("RS", [18.8, 42.2, 23.1, 46.2], &["RS", "XK"], "europe/serbia"),
    p("TN", [7.5, 30.2, 11.7, 37.6], &["TN"], "africa/tunisia"),
];

pub fn find(code: &str) -> Option<&'static Package> {
    CATALOG.iter().find(|p| p.code.eq_ignore_ascii_case(code.trim()))
}

impl Package {
    pub fn area(&self) -> Area {
        Area { west: self.bbox[0], south: self.bbox[1], east: self.bbox[2], north: self.bbox[3] }
    }
}

pub fn tiles_dir(data: &Path) -> PathBuf {
    super::dir(data).join("tiles")
}

pub const WORLD: &str = "world";

/// Archive of a package (or of the world).
pub fn file(data: &Path, code: &str) -> PathBuf {
    tiles_dir(data).join(format!("{code}.db"))
}

/// The downloaded packages, in catalog order.
pub fn downloaded(data: &Path) -> Vec<&'static Package> {
    CATALOG.iter().filter(|p| file(data, p.code).exists()).collect()
}

/// Bounding box containing all the downloaded packages.
pub fn bounds(list: &[&Package]) -> Option<[f64; 4]> {
    list.iter().map(|p| p.bbox).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
}

/// Countries whose places are shown: those of the downloaded packages.
pub fn countries(list: &[&Package]) -> Vec<&'static str> {
    list.iter().flat_map(|p| p.geonames.iter().copied()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_consistent() {
        for p in CATALOG {
            assert!(p.bbox[0] < p.bbox[2] && p.bbox[1] < p.bbox[3], "{}", p.code);
            assert_eq!(p.geonames[0], p.code);
        }
        let it = find("it").unwrap();
        assert_eq!(bounds(&[it, find("FR").unwrap()]), Some([-5.2, 35.4, 18.6, 51.1]));
    }
}
