// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Map files served by our own server, downloaded once into data/mappe/:
//! MapLibre GL JS (BSD-3-Clause) and the Protomaps label fonts (SIL Open Font
//! License). No external resources in the pages.

use anyhow::Result;
use std::path::Path;
use tracing::info;

pub const MAPLIBRE_VERSION: &str = "5.24.1";
pub const FONTS: &[&str] = &["Noto Sans Regular", "Noto Sans Medium", "Noto Sans Italic"];
const FONTS_BASE: &str = "https://protomaps.github.io/basemaps-assets/fonts";

async fn get(client: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    Ok(client.get(url).send().await?.error_for_status()?.bytes().await?.to_vec())
}

/// Downloads what is missing (files already present are kept).
pub async fn download(dir: &Path) -> Result<()> {
    let client = reqwest::Client::builder().user_agent(crate::crawl::user_agent()).build()?;
    let ml = dir.join("maplibre");
    std::fs::create_dir_all(&ml)?;
    for f in ["dist/maplibre-gl.js", "dist/maplibre-gl.css", "LICENSE.txt"] {
        let target = ml.join(f.rsplit('/').next().unwrap());
        if !target.exists() {
            let url = format!("https://unpkg.com/maplibre-gl@{MAPLIBRE_VERSION}/{f}");
            std::fs::write(&target, get(&client, &url).await?)?;
            info!("maps: downloaded {url}");
        }
    }
    for font in FONTS {
        let fd = dir.join("fonts").join(font);
        std::fs::create_dir_all(&fd)?;
        let mut n = 0;
        for start in (0..65536u32).step_by(256) {
            let name = format!("{start}-{}.pbf", start + 255);
            let target = fd.join(&name);
            if target.exists() {
                continue;
            }
            let url = format!("{FONTS_BASE}/{}/{name}", font.replace(' ', "%20"));
            match get(&client, &url).await {
                Ok(b) => {
                    std::fs::write(&target, b)?;
                    n += 1;
                }
                Err(e) => tracing::warn!("font {font} {name}: {e}"),
            }
        }
        info!("maps: font {font}, {n} new files");
    }
    Ok(())
}
