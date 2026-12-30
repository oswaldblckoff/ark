use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::pmtiles::{PmTileType, PmTilesReader};

const MAX_FEATURES_PER_TILE: usize = 650;
const MAX_POLYGONS_PER_VIEWPORT: usize = 1200;
const MAX_LINES_PER_VIEWPORT: usize = 1800;
const MAX_LABELS_PER_VIEWPORT: usize = 110;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VectorPolygonFeature {
    pub kind: String,
    pub rings: Vec<Vec<[f32; 2]>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VectorLineFeature {
    pub kind: String,
    pub points: Vec<[f32; 2]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VectorPlaceLabel {
    pub name: String,
    pub kind: String,
    pub lon: f32,
    pub lat: f32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DecodedMapViewport {
    pub tile_zoom: u8,
    pub tiles_decoded: usize,
    pub polygons: Vec<VectorPolygonFeature>,
    pub lines: Vec<VectorLineFeature>,
    pub labels: Vec<VectorPlaceLabel>,
}

#[inline]
fn decode_zigzag32(n: u32) -> i32 {
    ((n >> 1) as i32) ^ -((n & 1) as i32)
}

fn read_pb_varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    while *pos < buf.len() {
        let b = buf[*pos];
        *pos += 1;
        val |= u64::from(b & 0x7F) << shift;
        if (b & 0x80) == 0 {
            return Some(val);
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
    None
}

fn read_pb_bytes<'a>(buf: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    let len = usize::try_from(read_pb_varint(buf, pos)?).ok()?;
    if pos.saturating_add(len) > buf.len() {
        return None;
    }
    let slice = &buf[*pos..*pos + len];
    *pos += len;
    Some(slice)
}

fn skip_pb_field(buf: &[u8], pos: &mut usize, wire_type: u8) -> Option<()> {
    match wire_type {
        0 => {
            let _ = read_pb_varint(buf, pos)?;
            Some(())
        }
        1 => {
            if pos.saturating_add(8) > buf.len() {
                return None;
            }
            *pos += 8;
            Some(())
        }
        2 => {
            let _ = read_pb_bytes(buf, pos)?;
            Some(())
        }
        5 => {
            if pos.saturating_add(4) > buf.len() {
                return None;
            }
            *pos += 4;
            Some(())
        }
        _ => None,
    }
}

fn parse_mvt_value_string(buf: &[u8]) -> Option<String> {
    let mut pos = 0usize;
    while pos < buf.len() {
        let tag = read_pb_varint(buf, &mut pos)?;
        let field_num = tag >> 3;
        let wire = (tag & 0x07) as u8;
        if field_num == 1 && wire == 2 {
            let bytes = read_pb_bytes(buf, &mut pos)?;
            return Some(String::from_utf8_lossy(bytes).into_owned());
        }
        skip_pb_field(buf, &mut pos, wire)?;
    }
    None
}

#[inline]
fn tile_pixel_to_lon_lat(
    z: u8,
    tile_x: u32,
    tile_y: u32,
    extent: u32,
    px: i32,
    py: i32,
) -> [f32; 2] {
    let n = f64::from(1u32 << z);
    let ext = f64::from(extent.max(1));
    let nx = (f64::from(tile_x) + f64::from(px) / ext) / n;
    let ny = (f64::from(tile_y) + f64::from(py) / ext) / n;
    let lon = nx * 360.0 - 180.0;
    let lat = (PI * (1.0 - 2.0 * ny)).sinh().atan().to_degrees();
    [lon as f32, lat as f32]
}

pub fn lon_lat_to_tile_xy(z: u8, lon: f64, lat: f64) -> (u32, u32) {
    let n = f64::from(1u32 << z);
    let clamped_lon = lon.clamp(-179.9999, 179.9999);
    let clamped_lat = lat.clamp(-85.0511, 85.0511);
    let x = ((clamped_lon + 180.0) / 360.0 * n).floor();
    let lat_rad = clamped_lat.to_radians();
    let y = ((1.0 - (lat_rad.tan() + 1.0 / lat_rad.cos()).ln() / PI) / 2.0 * n).floor();
    let max_idx = (1u32 << z).saturating_sub(1);
    (
        (x.max(0.0) as u32).min(max_idx),
        (y.max(0.0) as u32).min(max_idx),
    )
}

fn classify_polygon_layer(layer_name: &str, kind_tag: &str) -> Option<&'static str> {
    match layer_name {
        "water" | "ocean" => Some("water"),
        "buildings" | "building" => Some("building"),
        "landuse" | "landcover" | "park" | "natural" => {
            if matches!(
                kind_tag,
                "park" | "forest" | "wood" | "grass" | "garden" | "nature_reserve" | "meadow"
            ) || layer_name == "park"
            {
                Some("park")
            } else if kind_tag == "water" || kind_tag == "Wetland" {
                Some("water")
            } else {
                None
            }
        }
        _ => None,
    }
}

fn classify_line_layer(layer_name: &str, kind_tag: &str, tile_zoom: u8) -> Option<&'static str> {
    match layer_name {
        "roads" | "transportation" => match kind_tag {
            "highway" | "motorway" | "trunk" => Some("highway"),
            "major_road" | "primary" | "secondary" => Some("major_road"),
            "rail" | "railway" => (tile_zoom >= 10).then_some("rail"),
            _ => (tile_zoom >= 12).then_some("minor_road"),
        },
        "boundaries" | "boundary" => Some("boundary"),
        "water" | "waterway" => (tile_zoom >= 9).then_some("waterway"),
        _ => None,
    }
}

fn classify_label_layer(layer_name: &str, kind_tag: &str, tile_zoom: u8) -> Option<&'static str> {
    match layer_name {
        "places" | "place" => match kind_tag {
            "country" | "region" | "state" | "city" | "locality" => Some("city"),
            "town" | "municipality" | "suburb" | "borough" => Some("town"),
            _ => (tile_zoom >= 12).then_some("neighborhood"),
        },
        "pois" | "poi" => (tile_zoom >= 14).then_some("poi"),
        _ => None,
    }
}

struct RawFeature<'a> {
    tags_packed: &'a [u8],
    geom_type: u8,
    geom_packed: &'a [u8],
}

fn parse_raw_feature(buf: &[u8]) -> Option<RawFeature<'_>> {
    let mut pos = 0usize;
    let mut tags_packed: &[u8] = &[];
    let mut geom_type = 0u8;
    let mut geom_packed: &[u8] = &[];

    while pos < buf.len() {
        let tag = read_pb_varint(buf, &mut pos)?;
        let field_num = tag >> 3;
        let wire = (tag & 0x07) as u8;
        match (field_num, wire) {
            (2, 2) => tags_packed = read_pb_bytes(buf, &mut pos)?,
            (3, 0) => geom_type = read_pb_varint(buf, &mut pos)? as u8,
            (4, 2) => geom_packed = read_pb_bytes(buf, &mut pos)?,
            _ => skip_pb_field(buf, &mut pos, wire)?,
        }
    }
    if geom_packed.is_empty() || geom_type == 0 {
        return None;
    }
    Some(RawFeature {
        tags_packed,
        geom_type,
        geom_packed,
    })
}

fn decode_feature_tags<'a>(
    packed: &[u8],
    keys: &'a [String],
    vals: &'a [Option<String>],
) -> HashMap<&'a str, &'a str> {
    let mut out = HashMap::new();
    let mut pos = 0usize;
    while pos < packed.len() {
        let Some(k_idx) = read_pb_varint(packed, &mut pos) else {
            break;
        };
        let Some(v_idx) = read_pb_varint(packed, &mut pos) else {
            break;
        };
        if let (Some(k), Some(Some(v))) = (keys.get(k_idx as usize), vals.get(v_idx as usize)) {
            out.insert(k.as_str(), v.as_str());
        }
    }
    out
}

fn decode_geometry_paths(
    packed: &[u8],
    z: u8,
    tile_x: u32,
    tile_y: u32,
    extent: u32,
    close_rings: bool,
) -> Vec<Vec<[f32; 2]>> {
    let mut paths: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut current: Vec<[f32; 2]> = Vec::new();
    let mut pos = 0usize;
    let mut cx: i32 = 0;
    let mut cy: i32 = 0;
    let mut last_px: i32 = i32::MIN;
    let mut last_py: i32 = i32::MIN;
    // Sub-tile pixel simplification threshold (~2 units in 4096 grid)
    let min_step = ((extent / 1024).max(1)) as i32;

    while pos < packed.len() {
        let Some(cmd_int) = read_pb_varint(packed, &mut pos) else {
            break;
        };
        let cmd_id = (cmd_int & 0x07) as u8;
        let cmd_count = (cmd_int >> 3) as usize;
        if cmd_count > 32_768 {
            break;
        }

        match cmd_id {
            1 => {
                // MoveTo
                for _ in 0..cmd_count {
                    if !current.is_empty() {
                        if close_rings
                            && current.len() >= 3
                            && current.first() != current.last()
                            && let Some(&first) = current.first()
                        {
                            current.push(first);
                        }
                        paths.push(std::mem::take(&mut current));
                    }
                    let Some(raw_dx) = read_pb_varint(packed, &mut pos) else {
                        return paths;
                    };
                    let Some(raw_dy) = read_pb_varint(packed, &mut pos) else {
                        return paths;
                    };
                    cx = cx.saturating_add(decode_zigzag32(raw_dx as u32));
                    cy = cy.saturating_add(decode_zigzag32(raw_dy as u32));
                    last_px = cx;
                    last_py = cy;
                    current.push(tile_pixel_to_lon_lat(z, tile_x, tile_y, extent, cx, cy));
                }
            }
            2 => {
                // LineTo
                for _ in 0..cmd_count {
                    let Some(raw_dx) = read_pb_varint(packed, &mut pos) else {
                        return paths;
                    };
                    let Some(raw_dy) = read_pb_varint(packed, &mut pos) else {
                        return paths;
                    };
                    cx = cx.saturating_add(decode_zigzag32(raw_dx as u32));
                    cy = cy.saturating_add(decode_zigzag32(raw_dy as u32));
                    if (cx - last_px).abs() >= min_step || (cy - last_py).abs() >= min_step {
                        last_px = cx;
                        last_py = cy;
                        current.push(tile_pixel_to_lon_lat(z, tile_x, tile_y, extent, cx, cy));
                    }
                }
            }
            7 => {
                // ClosePath
                if close_rings && current.len() >= 3 {
                    if let Some(&first) = current.first()
                        && current.last() != Some(&first)
                    {
                        current.push(first);
                    }
                    paths.push(std::mem::take(&mut current));
                }
            }
            _ => break,
        }
    }

    if !current.is_empty() {
        if close_rings
            && current.len() >= 3
            && current.first() != current.last()
            && let Some(&first) = current.first()
        {
            current.push(first);
        }
        paths.push(current);
    }
    paths
}

/// Decodes a single uncompressed Mapbox Vector Tile (`.pbf` / MVT v2.1) into geographic `[lon, lat]` features.
pub fn decode_mvt_tile_into(
    pbf_bytes: &[u8],
    z: u8,
    tile_x: u32,
    tile_y: u32,
    out: &mut DecodedMapViewport,
) {
    let mut pos = 0usize;
    while pos < pbf_bytes.len() {
        let Some(tag) = read_pb_varint(pbf_bytes, &mut pos) else {
            break;
        };
        let field_num = tag >> 3;
        let wire = (tag & 0x07) as u8;
        if field_num == 3 && wire == 2 {
            if let Some(layer_bytes) = read_pb_bytes(pbf_bytes, &mut pos) {
                decode_mvt_layer(layer_bytes, z, tile_x, tile_y, out);
            }
        } else if skip_pb_field(pbf_bytes, &mut pos, wire).is_none() {
            break;
        }
    }
}

fn decode_mvt_layer(buf: &[u8], z: u8, tile_x: u32, tile_y: u32, out: &mut DecodedMapViewport) {
    let mut pos = 0usize;
    let mut layer_name = String::new();
    let mut extent: u32 = 4096;
    let mut raw_features: Vec<&[u8]> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    let mut vals: Vec<Option<String>> = Vec::new();

    while pos < buf.len() {
        let Some(tag) = read_pb_varint(buf, &mut pos) else {
            break;
        };
        let field_num = tag >> 3;
        let wire = (tag & 0x07) as u8;
        match (field_num, wire) {
            (1, 2) => {
                if let Some(b) = read_pb_bytes(buf, &mut pos) {
                    layer_name = String::from_utf8_lossy(b).to_ascii_lowercase();
                }
            }
            (2, 2) => {
                if let Some(f) = read_pb_bytes(buf, &mut pos)
                    && raw_features.len() < MAX_FEATURES_PER_TILE
                {
                    raw_features.push(f);
                }
            }
            (3, 2) => {
                if let Some(k) = read_pb_bytes(buf, &mut pos) {
                    keys.push(String::from_utf8_lossy(k).into_owned());
                }
            }
            (4, 2) => {
                if let Some(v) = read_pb_bytes(buf, &mut pos) {
                    vals.push(parse_mvt_value_string(v));
                }
            }
            (5, 0) => {
                if let Some(ext) = read_pb_varint(buf, &mut pos) {
                    extent = (ext as u32).max(64);
                }
            }
            _ => {
                if skip_pb_field(buf, &mut pos, wire).is_none() {
                    break;
                }
            }
        }
    }

    if layer_name.is_empty() || raw_features.is_empty() {
        return;
    }

    // Skip heavy building footprints when zoomed out beyond city level
    if matches!(layer_name.as_str(), "buildings" | "building") && z < 13 {
        return;
    }

    for feat_bytes in raw_features {
        let Some(feat) = parse_raw_feature(feat_bytes) else {
            continue;
        };
        let tags = decode_feature_tags(feat.tags_packed, &keys, &vals);
        let kind_val = tags
            .get("pmap:kind")
            .or_else(|| tags.get("kind"))
            .or_else(|| tags.get("class"))
            .or_else(|| tags.get("subclass"))
            .copied()
            .unwrap_or("");

        match feat.geom_type {
            1 => {
                // Point (Place / POI label)
                if out.labels.len() >= MAX_LABELS_PER_VIEWPORT {
                    continue;
                }
                let Some(lbl_kind) = classify_label_layer(&layer_name, kind_val, z) else {
                    continue;
                };
                let Some(name) = tags
                    .get("name:en")
                    .or_else(|| tags.get("name"))
                    .copied()
                    .filter(|s| !s.trim().is_empty())
                else {
                    continue;
                };
                let pts = decode_geometry_paths(feat.geom_packed, z, tile_x, tile_y, extent, false);
                if let Some(first_pt) = pts.first().and_then(|p| p.first()) {
                    out.labels.push(VectorPlaceLabel {
                        name: name.to_owned(),
                        kind: lbl_kind.to_owned(),
                        lon: first_pt[0],
                        lat: first_pt[1],
                    });
                }
            }
            2 => {
                // LineString (Roads, Railways, Rivers, Boundaries)
                if out.lines.len() >= MAX_LINES_PER_VIEWPORT {
                    continue;
                }
                let Some(line_kind) = classify_line_layer(&layer_name, kind_val, z) else {
                    continue;
                };
                let paths =
                    decode_geometry_paths(feat.geom_packed, z, tile_x, tile_y, extent, false);
                for pts in paths {
                    if pts.len() >= 2 && out.lines.len() < MAX_LINES_PER_VIEWPORT {
                        out.lines.push(VectorLineFeature {
                            kind: line_kind.to_owned(),
                            points: pts,
                        });
                    }
                }
            }
            3 => {
                // Polygon (Water, Parks, Buildings)
                if out.polygons.len() >= MAX_POLYGONS_PER_VIEWPORT {
                    continue;
                }
                let Some(poly_kind) = classify_polygon_layer(&layer_name, kind_val) else {
                    continue;
                };
                let rings =
                    decode_geometry_paths(feat.geom_packed, z, tile_x, tile_y, extent, true);
                let valid_rings: Vec<Vec<[f32; 2]>> =
                    rings.into_iter().filter(|r| r.len() >= 3).collect();
                if !valid_rings.is_empty() {
                    out.polygons.push(VectorPolygonFeature {
                        kind: poly_kind.to_owned(),
                        rings: valid_rings,
                    });
                }
            }
            _ => {}
        }
    }
}

/// Samples and decodes vector tiles across all mounted `.pmtiles` archives covering the requested geographic box.
pub fn decode_viewport_from_readers(
    readers: &[Arc<PmTilesReader>],
    center_lat: f64,
    center_lon: f64,
    lat_span_deg: f64,
    lon_span_deg: f64,
) -> DecodedMapViewport {
    let mut viewport = DecodedMapViewport::default();
    if readers.is_empty() {
        return viewport;
    }

    let safe_lon_span = lon_span_deg.clamp(0.002, 180.0);
    let safe_lat_span = lat_span_deg.clamp(0.002, 140.0);
    let ideal_z = (360.0 / safe_lon_span).log2().round().clamp(0.0, 16.0) as u8;

    let min_lon = (center_lon - safe_lon_span * 0.6).clamp(-179.99, 179.99);
    let max_lon = (center_lon + safe_lon_span * 0.6).clamp(-179.99, 179.99);
    let min_lat = (center_lat - safe_lat_span * 0.6).clamp(-85.0, 85.0);
    let max_lat = (center_lat + safe_lat_span * 0.6).clamp(-85.0, 85.0);

    for reader in readers {
        let info = reader.info();
        if info.tile_type != PmTileType::Mvt {
            continue;
        }
        // Quick bounding-box overlap check against archive bounds
        if max_lon < info.bounds.min_lon
            || min_lon > info.bounds.max_lon
            || max_lat < info.bounds.min_lat
            || min_lat > info.bounds.max_lat
        {
            continue;
        }

        let z = ideal_z.clamp(info.min_zoom, info.max_zoom);
        viewport.tile_zoom = viewport.tile_zoom.max(z);

        let (x_min, y_min) = lon_lat_to_tile_xy(z, min_lon, max_lat);
        let (x_max, y_max) = lon_lat_to_tile_xy(z, max_lon, min_lat);

        let mut tile_coords = Vec::new();
        for tx in x_min..=x_max {
            for ty in y_min..=y_max {
                tile_coords.push((tx, ty));
                if tile_coords.len() >= 12 {
                    break;
                }
            }
            if tile_coords.len() >= 12 {
                break;
            }
        }

        for (tx, ty) in tile_coords {
            if let Ok(Some(tile)) = reader.read_tile(z, tx, ty) {
                viewport.tiles_decoded += 1;
                decode_mvt_tile_into(&tile.bytes, z, tx, ty, &mut viewport);
            }
        }
    }

    viewport
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_varint(buf: &mut Vec<u8>, mut v: u64) {
        loop {
            let mut b = (v & 0x7F) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            buf.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn push_bytes_field(buf: &mut Vec<u8>, field_num: u64, data: &[u8]) {
        push_varint(buf, (field_num << 3) | 2);
        push_varint(buf, data.len() as u64);
        buf.extend_from_slice(data);
    }

    fn zigzag(v: i32) -> u64 {
        ((v << 1) ^ (v >> 31)) as u32 as u64
    }

    #[test]
    fn decodes_mvt_protobuf_roads_and_place_labels_to_lon_lat() {
        // Build a synthetic MVT v2.1 tile with a `roads` LineString and a `places` Point label
        let mut road_feat = Vec::new();
        // tags = [0 (kind), 0 (highway)]
        let mut road_tags = Vec::new();
        push_varint(&mut road_tags, 0);
        push_varint(&mut road_tags, 0);
        push_bytes_field(&mut road_feat, 2, &road_tags);
        // geom_type = 2 (LineString)
        push_varint(&mut road_feat, 3 << 3);
        push_varint(&mut road_feat, 2);
        // geometry: MoveTo(1) (2048, 2048), LineTo(1) (+200, -150)
        let mut road_geom = Vec::new();
        push_varint(&mut road_geom, (1 << 3) | 1);
        push_varint(&mut road_geom, zigzag(2048));
        push_varint(&mut road_geom, zigzag(2048));
        push_varint(&mut road_geom, (1 << 3) | 2);
        push_varint(&mut road_geom, zigzag(200));
        push_varint(&mut road_geom, zigzag(-150));
        push_bytes_field(&mut road_feat, 4, &road_geom);

        let mut val_highway = Vec::new();
        push_bytes_field(&mut val_highway, 1, b"highway");

        let mut roads_layer = Vec::new();
        push_bytes_field(&mut roads_layer, 1, b"roads");
        push_bytes_field(&mut roads_layer, 2, &road_feat);
        push_bytes_field(&mut roads_layer, 3, b"kind");
        push_bytes_field(&mut roads_layer, 4, &val_highway);
        push_varint(&mut roads_layer, 5 << 3);
        push_varint(&mut roads_layer, 4096);

        let mut place_feat = Vec::new();
        let mut place_tags = Vec::new();
        push_varint(&mut place_tags, 0); // key 0 = kind
        push_varint(&mut place_tags, 0); // val 0 = city
        push_varint(&mut place_tags, 1); // key 1 = name
        push_varint(&mut place_tags, 1); // val 1 = Florence
        push_bytes_field(&mut place_feat, 2, &place_tags);
        push_varint(&mut place_feat, 3 << 3);
        push_varint(&mut place_feat, 1); // Point
        let mut place_geom = Vec::new();
        push_varint(&mut place_geom, (1 << 3) | 1);
        push_varint(&mut place_geom, zigzag(2048));
        push_varint(&mut place_geom, zigzag(2048));
        push_bytes_field(&mut place_feat, 4, &place_geom);

        let mut val_city = Vec::new();
        push_bytes_field(&mut val_city, 1, b"city");
        let mut val_florence = Vec::new();
        push_bytes_field(&mut val_florence, 1, b"Florence");

        let mut places_layer = Vec::new();
        push_bytes_field(&mut places_layer, 1, b"places");
        push_bytes_field(&mut places_layer, 2, &place_feat);
        push_bytes_field(&mut places_layer, 3, b"kind");
        push_bytes_field(&mut places_layer, 3, b"name");
        push_bytes_field(&mut places_layer, 4, &val_city);
        push_bytes_field(&mut places_layer, 4, &val_florence);

        let mut mvt_tile = Vec::new();
        push_bytes_field(&mut mvt_tile, 3, &roads_layer);
        push_bytes_field(&mut mvt_tile, 3, &places_layer);

        let mut vp = DecodedMapViewport::default();
        decode_mvt_tile_into(&mvt_tile, 12, 2176, 1495, &mut vp);

        assert_eq!(vp.lines.len(), 1);
        assert_eq!(vp.lines[0].kind, "highway");
        assert_eq!(vp.lines[0].points.len(), 2);
        assert_eq!(vp.labels.len(), 1);
        assert_eq!(vp.labels[0].name, "Florence");
        assert_eq!(vp.labels[0].kind, "city");
    }
}
