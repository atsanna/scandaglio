// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Formato PMTiles v3 (https://github.com/protomaps/PMTiles, spec v3): intestazione,
//! directory compresse con varint, identificativi di tile sulla curva di Hilbert.

use anyhow::{bail, Result};
use std::io::Read;

pub const HEADER_LEN: usize = 127;

#[derive(Debug, Clone)]
pub struct Header {
    pub root_offset: u64,
    pub root_length: u64,
    pub metadata_offset: u64,
    pub metadata_length: u64,
    pub leaf_offset: u64,
    pub tile_data_offset: u64,
    pub internal_compression: u8,
    pub tile_compression: u8,
    pub tile_type: u8,
    pub max_zoom: u8,
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

pub fn parse_header(b: &[u8]) -> Result<Header> {
    if b.len() < HEADER_LEN || &b[0..7] != b"PMTiles" || b[7] != 3 {
        bail!("non è un file PMTiles v3");
    }
    Ok(Header {
        root_offset: u64_at(b, 8),
        root_length: u64_at(b, 16),
        metadata_offset: u64_at(b, 24),
        metadata_length: u64_at(b, 32),
        leaf_offset: u64_at(b, 40),
        tile_data_offset: u64_at(b, 56),
        internal_compression: b[97],
        tile_compression: b[98],
        tile_type: b[99],
        max_zoom: b[101],
    })
}

/// Una voce di directory: tile (run_length ≥ 1) o rimando a una directory foglia (run_length 0).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Entry {
    pub tile_id: u64,
    pub offset: u64,
    pub length: u32,
    pub run_length: u32,
}

/// Decomprime secondo la compressione interna dell'archivio (1 nessuna, 2 gzip, 4 zstd).
pub fn decompress(data: &[u8], compression: u8) -> Result<Vec<u8>> {
    match compression {
        0 | 1 => Ok(data.to_vec()),
        2 => {
            let mut out = Vec::new();
            flate2::read::GzDecoder::new(data).read_to_end(&mut out)?;
            Ok(out)
        }
        4 => Ok(zstd::decode_all(data)?),
        c => bail!("compressione PMTiles non supportata: {c}"),
    }
}

fn varint(b: &[u8], pos: &mut usize) -> Result<u64> {
    let mut v = 0u64;
    let mut shift = 0;
    loop {
        let Some(&byte) = b.get(*pos) else { bail!("directory PMTiles troncata") };
        *pos += 1;
        v |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Ok(v);
        }
        shift += 7;
        if shift > 63 {
            bail!("varint troppo lungo");
        }
    }
}

/// Decodifica una directory già decompressa.
pub fn parse_directory(b: &[u8]) -> Result<Vec<Entry>> {
    let mut pos = 0;
    let n = varint(b, &mut pos)? as usize;
    let mut e = vec![Entry { tile_id: 0, offset: 0, length: 0, run_length: 0 }; n];
    let mut last = 0u64;
    for x in e.iter_mut() {
        last += varint(b, &mut pos)?;
        x.tile_id = last;
    }
    for x in e.iter_mut() {
        x.run_length = varint(b, &mut pos)? as u32;
    }
    for x in e.iter_mut() {
        x.length = varint(b, &mut pos)? as u32;
    }
    for i in 0..n {
        let v = varint(b, &mut pos)?;
        e[i].offset = if v == 0 && i > 0 { e[i - 1].offset + e[i - 1].length as u64 } else { v.saturating_sub(1) };
    }
    Ok(e)
}

/// Identificativo di una tile: posizione cumulata sulle curve di Hilbert dei livelli.
pub fn zxy_to_id(z: u8, x: u32, y: u32) -> u64 {
    let base = ((1u64 << (2 * z as u64)) - 1) / 3;
    let n = 1u64 << z;
    let (mut x, mut y) = (x as u64, y as u64);
    let mut d = 0u64;
    let mut s = n / 2;
    while s > 0 {
        let rx = ((x & s) > 0) as u64;
        let ry = ((y & s) > 0) as u64;
        d += s * s * ((3 * rx) ^ ry);
        if ry == 0 {
            if rx == 1 {
                x = n - 1 - x;
                y = n - 1 - y;
            }
            std::mem::swap(&mut x, &mut y);
        }
        s /= 2;
    }
    base + d
}

/// Livello di zoom di un identificativo.
pub fn id_zoom(id: u64) -> u8 {
    let mut z = 0u8;
    let mut acc = 0u64;
    loop {
        let count = 1u64 << (2 * z as u64);
        if id < acc + count {
            return z;
        }
        acc += count;
        z += 1;
    }
}

/// Inverso di zxy_to_id.
pub fn id_to_zxy(id: u64) -> (u8, u32, u32) {
    let z = id_zoom(id);
    let base = ((1u64 << (2 * z as u64)) - 1) / 3;
    let n = 1u64 << z;
    let mut t = id - base;
    let (mut x, mut y) = (0u64, 0u64);
    let mut s = 1u64;
    while s < n {
        let rx = 1 & (t / 2);
        let ry = 1 & (t ^ rx);
        if ry == 0 {
            if rx == 1 {
                x = s - 1 - x;
                y = s - 1 - y;
            }
            std::mem::swap(&mut x, &mut y);
        }
        x += s * rx;
        y += s * ry;
        t /= 4;
        s *= 2;
    }
    (z, x as u32, y as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identificativi_dalla_specifica() {
        assert_eq!(zxy_to_id(0, 0, 0), 0);
        assert_eq!(zxy_to_id(1, 0, 0), 1);
        assert_eq!(zxy_to_id(1, 0, 1), 2);
        assert_eq!(zxy_to_id(1, 1, 1), 3);
        assert_eq!(zxy_to_id(1, 1, 0), 4);
        assert_eq!(zxy_to_id(2, 0, 0), 5);
        for (z, x, y) in [(5u8, 17u32, 11u32), (12, 2190, 1530), (15, 17500, 12000)] {
            assert_eq!(id_to_zxy(zxy_to_id(z, x, y)), (z, x, y));
        }
    }

    #[test]
    fn directory() {
        // 2 voci: tile 3 (lunghezza 10, offset 0), tile 4 contigua (lunghezza 5).
        let raw = [2u8, 3, 1, 1, 1, 10, 5, 1, 0];
        let d = parse_directory(&raw).unwrap();
        assert_eq!(d[0], Entry { tile_id: 3, offset: 0, length: 10, run_length: 1 });
        assert_eq!(d[1], Entry { tile_id: 4, offset: 10, length: 5, run_length: 1 });
    }
}
