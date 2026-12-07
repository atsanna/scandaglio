// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! MapLibre style for the Protomaps tiles (v4 schema): light colours, labels in
//! the interface language with the local name as a fallback. URLs are relative:
//! the page completes them with the site's origin.

use serde_json::{json, Value};

const REGULAR: &str = "Noto Sans Regular";
const MEDIUM: &str = "Noto Sans Medium";
const ITALIC: &str = "Noto Sans Italic";

fn fill(id: &str, layer: &str, kinds: &[&str], color: &str, minzoom: u8) -> Value {
    let mut l = json!({"id": id, "type": "fill", "source": "osm", "source-layer": layer, "minzoom": minzoom, "paint": {"fill-color": color}});
    if !kinds.is_empty() {
        l["filter"] = json!(["in", ["get", "kind"], ["literal", kinds]]);
    }
    l
}

/// Road width that grows with the zoom: (zoom, width) pairs.
fn width(stops: &[(f32, f32)]) -> Value {
    let mut v = vec![json!("interpolate"), json!(["exponential", 1.6]), json!(["zoom"])];
    for (z, w) in stops {
        v.push(json!(z));
        v.push(json!(w));
    }
    Value::Array(v)
}

fn road(id: &str, kinds: &[&str], color: &str, stops: &[(f32, f32)], minzoom: u8, tunnel: bool) -> Value {
    json!({"id": id, "type": "line", "source": "osm", "source-layer": "roads", "minzoom": minzoom,
        "filter": ["all", ["in", ["get", "kind"], ["literal", kinds]], ["==", ["coalesce", ["get", "is_tunnel"], false], tunnel]],
        "layout": {"line-cap": "round", "line-join": "round"},
        "paint": {"line-color": color, "line-width": width(stops), "line-opacity": if tunnel { 0.5 } else { 1.0 }}})
}

pub fn style(lang: &str, max_zoom: u8) -> Value {
    let name = json!(["coalesce", ["get", format!("name:{lang}")], ["get", "name"]]);
    let hw: &[(f32, f32)] = &[(5.0, 0.6), (10.0, 1.6), (14.0, 5.0), (18.0, 22.0)];
    let major: &[(f32, f32)] = &[(7.0, 0.4), (11.0, 1.0), (14.0, 3.5), (18.0, 16.0)];
    let minor: &[(f32, f32)] = &[(11.0, 0.3), (14.0, 1.6), (18.0, 10.0)];
    let casing = |s: &[(f32, f32)]| s.iter().map(|(z, w)| (*z, w * 1.0 + if *z >= 12.0 { 1.4 } else { 0.4 })).collect::<Vec<_>>();
    let shadow = f64::from(crate::config::current().maps.shadow_3d.min(100)) / 100.0;
    let mut layers = vec![
        json!({"id": "background", "type": "background", "paint": {"background-color": "#cfe3ef"}}),
        fill("earth", "earth", &[], "#f3f1ec", 0),
        fill("landcover-forest", "landcover", &["forest"], "#dbe8cf", 0),
        fill("landcover-grass", "landcover", &["grassland", "scrub", "farmland"], "#e8eedb", 0),
        fill("landcover-barren", "landcover", &["barren", "glacier"], "#efede6", 0),
        fill("landcover-urban", "landcover", &["urban_area"], "#ebe7e0", 0),
        fill("landuse-park", "landuse", &["park", "national_park", "nature_reserve", "protected_area", "garden", "golf_course", "forest", "wood", "grass", "meadow", "recreation_ground", "playground", "pitch"], "#d6e8c8", 6),
        fill("landuse-residential", "landuse", &["residential", "neighbourhood"], "#ece8e1", 11),
        fill("landuse-special", "landuse", &["hospital", "school", "university", "college", "kindergarten", "cemetery", "military"], "#ebe3e3", 11),
        fill("landuse-industrial", "landuse", &["industrial", "commercial", "retail", "railway", "aerodrome"], "#e8e4ec", 10),
        fill("landuse-beach", "landuse", &["beach", "sand"], "#f4ecd2", 10),
        json!({"id": "water", "type": "fill", "source": "osm", "source-layer": "water", "filter": ["==", ["geometry-type"], "Polygon"], "paint": {"fill-color": "#aad3ea"}}),
        json!({"id": "water-lines", "type": "line", "source": "osm", "source-layer": "water", "minzoom": 9, "filter": ["==", ["geometry-type"], "LineString"],
            "paint": {"line-color": "#aad3ea", "line-width": width(&[(9.0, 0.5), (14.0, 2.0), (18.0, 6.0)])}}),
        json!({"id": "buildings", "type": "fill", "source": "osm", "source-layer": "buildings", "minzoom": 14, "paint": {"fill-color": "#e2ddd5", "fill-outline-color": "#d3ccc1"}}),
        json!({"id": "boundaries-region", "type": "line", "source": "osm", "source-layer": "boundaries", "filter": ["!=", ["get", "kind"], "country"],
            "paint": {"line-color": "#b9a8c4", "line-dasharray": [3, 2], "line-width": 0.8}}),
        json!({"id": "boundaries-country", "type": "line", "source": "osm", "source-layer": "boundaries", "filter": ["==", ["get", "kind"], "country"],
            "paint": {"line-color": "#9a86a8", "line-width": width(&[(2.0, 0.6), (8.0, 1.6), (14.0, 3.0)])}}),
        road("tunnels", &["highway", "major_road", "minor_road"], "#ffffff", minor, 12, true),
        road("roads-path", &["path"], "#c8bfb2", &[(14.0, 0.6), (18.0, 2.5)], 14, false),
        road("roads-minor-casing", &["minor_road", "other"], "#ddd6cb", &casing(minor), 12, false),
        road("roads-major-casing", &["major_road"], "#e0c48f", &casing(major), 9, false),
        road("roads-highway-casing", &["highway"], "#d9915f", &casing(hw), 7, false),
        road("roads-minor", &["minor_road", "other"], "#ffffff", minor, 11, false),
        road("roads-major", &["major_road"], "#fde7a8", major, 7, false),
        road("roads-highway", &["highway"], "#f6b77b", hw, 5, false),
        json!({"id": "rail", "type": "line", "source": "osm", "source-layer": "roads", "minzoom": 9, "filter": ["==", ["get", "kind"], "rail"],
            "paint": {"line-color": "#a8a39b", "line-dasharray": [3, 3], "line-width": width(&[(9.0, 0.5), (15.0, 1.6)])}}),
        // Soft ground shadow around the 3D buildings (maps.shadow_3d): a dark,
        // blurred outline under the extrusion, which covers its inner half;
        // about 3–4 m wide on the ground at every zoom.
        json!({"id": "buildings-shadow", "type": "line", "source": "osm", "source-layer": "buildings", "minzoom": 14,
            "layout": {"visibility": "none", "line-join": "round"},
            "paint": {"line-color": "#1f1a15",
                "line-opacity": ["interpolate", ["linear"], ["zoom"], 14, (shadow * 0.8).min(1.0), 16, (shadow * 1.8).min(1.0)],
                "line-width": ["interpolate", ["exponential", 2], ["zoom"], 14, 1.5, 18, 24],
                "line-blur": ["interpolate", ["exponential", 2], ["zoom"], 14, 1.5, 18, 20]}}),
        // 3D buildings (height from the OSM data, 8 m if missing): turned on by the 3D button.
        // Walls are darker at the bottom (vertical gradient), the light comes from above.
        json!({"id": "buildings-3d", "type": "fill-extrusion", "source": "osm", "source-layer": "buildings", "minzoom": 14,
            "layout": {"visibility": "none"},
            "paint": {"fill-extrusion-color": "#ddd6cc", "fill-extrusion-opacity": 0.9, "fill-extrusion-vertical-gradient": true,
                "fill-extrusion-height": ["coalesce", ["get", "height"], 8], "fill-extrusion-base": ["coalesce", ["get", "min_height"], 0]}}),
        json!({"id": "road-labels", "type": "symbol", "source": "osm", "source-layer": "roads", "minzoom": 13,
            "layout": {"symbol-placement": "line", "text-field": name, "text-font": [REGULAR], "text-size": 11},
            "paint": {"text-color": "#6b6359", "text-halo-color": "#ffffff", "text-halo-width": 1.4}}),
        json!({"id": "water-labels", "type": "symbol", "source": "osm", "source-layer": "water", "filter": ["==", ["geometry-type"], "Point"],
            "layout": {"text-field": name, "text-font": [ITALIC], "text-size": 12, "text-max-width": 7},
            "paint": {"text-color": "#4f7fa3", "text-halo-color": "#cfe3ef", "text-halo-width": 1}}),
        // Points of interest: an icon per category (drawn by the page, "poi-<kind>")
        // with the name below; a click opens the panel with the web search.
        // Only points with a name, plus a few services useful even without one
        // (parking, ATMs, fuel…): no benches, trees, crossings, street lamps.
        json!({"id": "pois", "type": "symbol", "source": "osm", "source-layer": "pois", "minzoom": 15,
            "filter": ["any", ["has", "name"], ["in", ["get", "kind"], ["literal", ["parking", "atm", "fuel", "charging_station", "pharmacy", "bus_stop", "toilets"]]]],
            "layout": {"visibility": "none", "icon-image": ["concat", "poi-", ["get", "kind"]], "icon-size": 1, "icon-padding": 2, "icon-anchor": "bottom",
                "text-field": name, "text-font": [MEDIUM], "text-size": 12, "text-anchor": "top", "text-offset": [0, 0.2], "text-max-width": 9,
                "text-optional": true, "symbol-sort-key": ["get", "min_zoom"]},
            "paint": {"text-color": "#241e18", "text-halo-color": "#ffffff", "text-halo-width": 2, "text-halo-blur": 0.3}}),
        // House numbers: off, turned on by the house-numbers button.
        json!({"id": "housenumbers", "type": "symbol", "source": "osm", "source-layer": "buildings", "minzoom": 16, "filter": ["has", "addr_housenumber"],
            "layout": {"visibility": "none", "text-field": ["get", "addr_housenumber"], "text-font": [MEDIUM],
                "text-size": ["interpolate", ["linear"], ["zoom"], 16, 12, 19, 16], "text-allow-overlap": true, "text-padding": 0},
            "paint": {"text-color": "#1f1a15", "text-halo-color": "#ffffff", "text-halo-width": 2.2, "text-halo-blur": 0.3}}),
        json!({"id": "places", "type": "symbol", "source": "osm", "source-layer": "places",
            "layout": {"text-field": name, "text-font": ["case", ["==", ["get", "kind"], "country"], ["literal", [MEDIUM]], ["literal", [REGULAR]]],
                "text-size": ["case", ["==", ["get", "kind"], "country"], 14, ["==", ["get", "kind"], "region"], 12,
                    ["step", ["coalesce", ["get", "population_rank"], 0], 10, 9, 11, 11, 12, 13, 14, 15, 16]],
                "text-transform": ["case", ["==", ["get", "kind"], "region"], "uppercase", "none"],
                "text-letter-spacing": ["case", ["==", ["get", "kind"], "region"], 0.08, 0],
                "text-max-width": 8, "symbol-sort-key": ["coalesce", ["get", "min_zoom"], 20]},
            "paint": {"text-color": ["case", ["==", ["get", "kind"], "region"], "#8a7a96", "#3b3631"], "text-halo-color": "#ffffff", "text-halo-width": 1.6}}),
    ];
    layers.retain(|l| !l.is_null());
    json!({
        "version": 8,
        "glyphs": "/maps/font/{fontstack}/{range}.pbf",
        // Light almost from above and a bit stronger than usual: light roofs, darker
        // walls (and darker at the bottom, with the 3D buildings' vertical gradient).
        "light": {"anchor": "viewport", "position": [1.15, 210, 25], "intensity": 0.6, "color": "#ffffff"},
        "sources": {"osm": {"type": "vector", "tiles": ["/maps/tile/{z}/{x}/{y}"], "minzoom": 0, "maxzoom": max_zoom,
            "attribution": "<a href=\"https://www.openstreetmap.org/copyright\">© OpenStreetMap</a> · <a href=\"https://protomaps.com\">Protomaps</a> · <a href=\"https://www.geonames.org\">GeoNames</a>"}},
        "layers": layers
    })
}

/// Adds the satellite imagery (off): above the fills, below roads and labels, so
/// that with the Satellite button the map becomes "hybrid".
pub fn add_satellite(style: &mut Value, min_zoom: u8, max_zoom: u8) {
    style["sources"]["sat"] = json!({"type": "raster", "tiles": ["/maps/sat/{z}/{x}/{y}"], "tileSize": 256, "minzoom": min_zoom, "maxzoom": max_zoom,
        "attribution": super::satellite::ATTRIBUTION});
    let layer = json!({"id": "satellite", "type": "raster", "source": "sat", "layout": {"visibility": "none"}});
    if let Some(layers) = style["layers"].as_array_mut() {
        let at = layers.iter().position(|l| l["id"] == "boundaries-region").unwrap_or(layers.len());
        layers.insert(at, layer);
    }
}

/// Sea colour under the imagery (satellite and orthophotos), like the open sea in the photos.
pub const SAT_SEA: &str = "#0f2436";

/// Adds the orthophotos (off) right above the satellite imagery, only within the
/// box they cover: elsewhere, and below their minimum zoom, the satellite stays.
pub fn add_ortho(style: &mut Value, min_zoom: u8, max_zoom: u8, bounds: [f64; 4]) {
    style["sources"]["orto"] = json!({"type": "raster", "tiles": ["/maps/ortho/{z}/{x}/{y}"], "tileSize": 256, "minzoom": min_zoom, "maxzoom": max_zoom,
        "bounds": bounds, "attribution": super::ortho::ATTRIBUTION});
    let layer = json!({"id": "ortho", "type": "raster", "source": "orto", "minzoom": min_zoom, "layout": {"visibility": "none"}});
    // From afar the open sea gets a single dark colour: the AGEA frames along the
    // coast have a lighter sea and would leave visible rectangles. Close up
    // (zoom 12–14) it fades out and shows the real sea of harbours and beaches.
    let sea = json!({"id": "sat-sea", "type": "fill", "source": "osm", "source-layer": "water", "maxzoom": 14,
        "filter": ["in", ["get", "kind"], ["literal", ["ocean", "bay"]]], "layout": {"visibility": "none"},
        "paint": {"fill-color": SAT_SEA, "fill-opacity": ["interpolate", ["linear"], ["zoom"], 11, 1, 14, 0]}});
    if let Some(layers) = style["layers"].as_array_mut() {
        // Above the satellite layer if present, otherwise where it would go: below boundaries, roads and labels.
        let at = layers.iter().position(|l| l["id"] == "satellite").map(|i| i + 1)
            .or_else(|| layers.iter().position(|l| l["id"] == "boundaries-region"))
            .unwrap_or(layers.len());
        layers.insert(at, sea);
        layers.insert(at, layer);
    }
}

/// Adds the terrain model (off): a raster-dem source in Terrarium format and a
/// hillshade layer; the 3D button turns both on.
pub fn add_terrain(style: &mut Value, max_zoom: u8) {
    style["sources"]["dem"] = json!({"type": "raster-dem", "tiles": ["/maps/dem/{z}/{x}/{y}"], "tileSize": 256, "maxzoom": max_zoom,
        "encoding": "terrarium", "attribution": super::terrain::ATTRIBUTION});
    // The hillshade uses a separate source (same tiles): MapLibre renders better this way.
    style["sources"]["dem-hs"] = style["sources"]["dem"].clone();
    let layer = json!({"id": "hillshade", "type": "hillshade", "source": "dem-hs", "layout": {"visibility": "none"},
        "paint": {"hillshade-exaggeration": 0.35, "hillshade-shadow-color": "#5a5244", "hillshade-highlight-color": "#ffffff"}});
    if let Some(layers) = style["layers"].as_array_mut() {
        let at = layers.iter().position(|l| l["id"] == "water").unwrap_or(1);
        layers.insert(at, layer);
    }
}
