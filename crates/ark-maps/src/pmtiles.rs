use std::fmt;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use ark_types::{ArkError, PackageId};
use ark_vfs::{ArchiveSource, FileArchiveSource};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};

const PMTILES_MAGIC: &[u8; 7] = b"PMTiles";
const PMTILES_V3: u8 = 3;
const PMTILES_HEADER_BYTES: usize = 127;
const MAX_DECOMPRESSED_TILE_OR_DIR_BYTES: usize = 16 * 1024 * 1024;
const MAX_LEAF_DEPTH: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PmTileType {
    Mvt,
    Png,
    Jpeg,
    Webp,
    Avif,
    Unknown,
}

impl PmTileType {
    fn from_byte(b: u8) -> Self {
        match b {
            1 => Self::Mvt,
            2 => Self::Png,
            3 => Self::Jpeg,
            4 => Self::Webp,
            5 => Self::Avif,
            _ => Self::Unknown,
        }
    }

    pub fn content_type(self) -> &'static str {
        match self {
            Self::Mvt => "application/vnd.mapbox-vector-tile",
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
            Self::Avif => "image/avif",
            Self::Unknown => "application/octet-stream",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PmCompression {
    None,
    Gzip,
    Zstd,
    Unsupported(u8),
}

impl PmCompression {
    fn from_byte(b: u8) -> Self {
        match b {
            0 | 1 => Self::None,
            2 => Self::Gzip,
            4 => Self::Zstd,
            other => Self::Unsupported(other),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapBounds {
    pub min_lon: f64,
    pub min_lat: f64,
    pub max_lon: f64,
    pub max_lat: f64,
    pub center_lon: f64,
    pub center_lat: f64,
    pub center_zoom: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PmTilesHeaderInfo {
    pub map_id: PackageId,
    pub tile_type: PmTileType,
    pub min_zoom: u8,
    pub max_zoom: u8,
    pub addressed_tiles_count: u64,
    pub archive_bytes: u64,
    pub bounds: MapBounds,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapTile {
    pub z: u8,
    pub x: u32,
    pub y: u32,
    pub content_type: &'static str,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
struct PmDirEntry {
    tile_id: u64,
    offset: u64,
    length: u32,
    run_length: u32,
}

/// Converts Web Mercator `(z, x, y)` tile coordinates into a PMTiles v3 Hilbert pyramid `tile_id`.
pub fn zxy_to_tile_id(z: u8, x: u32, y: u32) -> Result<u64, ArkError> {
    if z > 26 {
        return Err(ArkError::UnsupportedFormat {
            format: "pmtiles",
            detail: format!("zoom level {z} exceeds maximum 26"),
        });
    }
    if z == 0 {
        if x == 0 && y == 0 {
            return Ok(0);
        }
        return Err(ArkError::InvalidVirtualPath {
            path: format!("{z}/{x}/{y}"),
            reason: "x and y must be 0 at zoom 0",
        });
    }

    let dim = 1u64 << z;
    let mut tx = u64::from(x);
    let mut ty = u64::from(y);
    if tx >= dim || ty >= dim {
        return Err(ArkError::InvalidVirtualPath {
            path: format!("{z}/{x}/{y}"),
            reason: "tile x/y out of range for zoom level",
        });
    }

    let base = ((1u64 << (2 * z)) - 1) / 3;
    let mut acc = 0u64;
    let mut s = dim / 2;
    while s > 0 {
        let rx = u64::from((tx & s) > 0);
        let ry = u64::from((ty & s) > 0);
        acc += s * s * ((3 * rx) ^ ry);
        tx &= s - 1;
        ty &= s - 1;
        hilbert_rotate(s, &mut tx, &mut ty, rx, ry);
        s /= 2;
    }

    Ok(base + acc)
}

fn hilbert_rotate(n: u64, x: &mut u64, y: &mut u64, rx: u64, ry: u64) {
    if ry == 0 {
        if rx == 1 {
            *x = (n - 1) - *x;
            *y = (n - 1) - *y;
        }
        std::mem::swap(x, y);
    }
}

fn read_u64_le(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        b[off],
        b[off + 1],
        b[off + 2],
        b[off + 3],
        b[off + 4],
        b[off + 5],
        b[off + 6],
        b[off + 7],
    ])
}

fn read_i32_le(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn read_varint(buf: &[u8], cursor: &mut usize) -> Result<u64, ArkError> {
    let mut result = 0u64;
    let mut shift = 0u32;
    while *cursor < buf.len() {
        let byte = buf[*cursor];
        *cursor += 1;
        result |= u64::from(byte & 0x7F) << shift;
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift >= 64 {
            return Err(ArkError::CorruptArchive {
                format: "pmtiles",
                reason: "varint overflow in directory".into(),
            });
        }
    }
    Err(ArkError::CorruptArchive {
        format: "pmtiles",
        reason: "unexpected EOF while reading varint".into(),
    })
}

fn decompress_pm_bytes(raw: &[u8], comp: PmCompression) -> Result<Vec<u8>, ArkError> {
    match comp {
        PmCompression::None => Ok(raw.to_vec()),
        PmCompression::Gzip => {
            let decoder = GzDecoder::new(raw);
            read_bounded_stream(decoder)
        }
        PmCompression::Zstd => {
            let decoder = ruzstd::decoding::StreamingDecoder::new(raw).map_err(|e| {
                ArkError::CorruptArchive {
                    format: "pmtiles",
                    reason: format!("zstd decode error: {e}"),
                }
            })?;
            read_bounded_stream(decoder)
        }
        PmCompression::Unsupported(id) => Err(ArkError::UnsupportedFormat {
            format: "pmtiles",
            detail: format!("compression id {id}"),
        }),
    }
}

fn read_bounded_stream(mut reader: impl Read) -> Result<Vec<u8>, ArkError> {
    let mut out = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if out.len().saturating_add(n) > MAX_DECOMPRESSED_TILE_OR_DIR_BYTES {
            return Err(ArkError::DecompressionLimitExceeded {
                limit: MAX_DECOMPRESSED_TILE_OR_DIR_BYTES,
            });
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

fn parse_pmtiles_directory(bytes: &[u8]) -> Result<Vec<PmDirEntry>, ArkError> {
    let mut cursor = 0usize;
    let count_u64 = read_varint(bytes, &mut cursor)?;
    let count = usize::try_from(count_u64).unwrap_or(0);
    if count > 2_000_000 {
        return Err(ArkError::DecompressionLimitExceeded {
            limit: MAX_DECOMPRESSED_TILE_OR_DIR_BYTES,
        });
    }

    let mut tile_ids = Vec::with_capacity(count);
    let mut last_id = 0u64;
    for _ in 0..count {
        let delta = read_varint(bytes, &mut cursor)?;
        last_id = last_id.saturating_add(delta);
        tile_ids.push(last_id);
    }

    let mut run_lengths = Vec::with_capacity(count);
    for _ in 0..count {
        let rl = u32::try_from(read_varint(bytes, &mut cursor)?).unwrap_or(u32::MAX);
        run_lengths.push(rl);
    }

    let mut lengths = Vec::with_capacity(count);
    for _ in 0..count {
        let len = u32::try_from(read_varint(bytes, &mut cursor)?).unwrap_or(u32::MAX);
        lengths.push(len);
    }

    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let raw_off = read_varint(bytes, &mut cursor)?;
        let offset = if i > 0 && raw_off == 0 {
            let prev: &PmDirEntry = &entries[i - 1];
            prev.offset.saturating_add(u64::from(prev.length))
        } else {
            raw_off.saturating_sub(1)
        };
        entries.push(PmDirEntry {
            tile_id: tile_ids[i],
            offset,
            length: lengths[i],
            run_length: run_lengths[i],
        });
    }

    Ok(entries)
}

/// Zero-copy Protomaps `.pmtiles` v3 reader serving vector/raster map tiles directly by byte offset.
pub struct PmTilesReader {
    source: Arc<dyn ArchiveSource>,
    info: PmTilesHeaderInfo,
    json_meta_offset: u64,
    json_meta_bytes: u64,
    leaf_dirs_offset: u64,
    tile_data_offset: u64,
    internal_comp: PmCompression,
    tile_comp: PmCompression,
    root_dir: Vec<PmDirEntry>,
}

impl fmt::Debug for PmTilesReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PmTilesReader")
            .field("info", &self.info)
            .field("root_entries", &self.root_dir.len())
            .finish()
    }
}

impl PmTilesReader {
    pub fn open_file(map_id: PackageId, path: impl AsRef<Path>) -> Result<Self, ArkError> {
        let source = Arc::new(FileArchiveSource::open(path)?);
        Self::open_source(map_id, source)
    }

    pub fn open_source(
        map_id: PackageId,
        source: Arc<dyn ArchiveSource>,
    ) -> Result<Self, ArkError> {
        let archive_bytes = source.size_bytes();
        if archive_bytes < PMTILES_HEADER_BYTES as u64 {
            return Err(ArkError::CorruptArchive {
                format: "pmtiles",
                reason: "file smaller than 127-byte PMTiles v3 header".into(),
            });
        }

        let h = source.read_at(0, PMTILES_HEADER_BYTES)?;
        if &h[0..7] != PMTILES_MAGIC {
            return Err(ArkError::CorruptArchive {
                format: "pmtiles",
                reason: "invalid PMTiles magic header".into(),
            });
        }
        if h[7] != PMTILES_V3 {
            return Err(ArkError::UnsupportedFormat {
                format: "pmtiles",
                detail: format!("PMTiles version {} (expected v3)", h[7]),
            });
        }

        let root_dir_offset = read_u64_le(&h, 8);
        let root_dir_bytes = read_u64_le(&h, 16);
        let json_meta_offset = read_u64_le(&h, 24);
        let json_meta_bytes = read_u64_le(&h, 32);
        let leaf_dirs_offset = read_u64_le(&h, 40);
        let tile_data_offset = read_u64_le(&h, 56);
        let addressed_tiles_count = read_u64_le(&h, 72);

        let internal_comp = PmCompression::from_byte(h[97]);
        let tile_comp = PmCompression::from_byte(h[98]);
        let tile_type = PmTileType::from_byte(h[99]);
        let min_zoom = h[100];
        let max_zoom = h[101];

        let bounds = MapBounds {
            min_lon: f64::from(read_i32_le(&h, 102)) / 10_000_000.0,
            min_lat: f64::from(read_i32_le(&h, 106)) / 10_000_000.0,
            max_lon: f64::from(read_i32_le(&h, 110)) / 10_000_000.0,
            max_lat: f64::from(read_i32_le(&h, 114)) / 10_000_000.0,
            center_zoom: h[118],
            center_lon: f64::from(read_i32_le(&h, 119)) / 10_000_000.0,
            center_lat: f64::from(read_i32_le(&h, 123)) / 10_000_000.0,
        };

        let root_len =
            usize::try_from(root_dir_bytes).map_err(|_| ArkError::DecompressionLimitExceeded {
                limit: MAX_DECOMPRESSED_TILE_OR_DIR_BYTES,
            })?;
        let raw_root = source.read_at(root_dir_offset, root_len)?;
        let decompressed_root = decompress_pm_bytes(&raw_root, internal_comp)?;
        let root_dir = parse_pmtiles_directory(&decompressed_root)?;

        Ok(Self {
            source,
            info: PmTilesHeaderInfo {
                map_id,
                tile_type,
                min_zoom,
                max_zoom,
                addressed_tiles_count,
                archive_bytes,
                bounds,
            },
            json_meta_offset,
            json_meta_bytes,
            leaf_dirs_offset,
            tile_data_offset,
            internal_comp,
            tile_comp,
            root_dir,
        })
    }

    pub fn info(&self) -> &PmTilesHeaderInfo {
        &self.info
    }

    pub fn read_metadata_json(&self) -> Result<String, ArkError> {
        if self.json_meta_bytes == 0 {
            return Ok("{}".to_owned());
        }
        let len = usize::try_from(self.json_meta_bytes).unwrap_or(0);
        let raw = self.source.read_at(self.json_meta_offset, len)?;
        let decompressed = decompress_pm_bytes(&raw, self.internal_comp)?;
        Ok(String::from_utf8_lossy(&decompressed).into_owned())
    }

    pub fn read_tile(&self, z: u8, x: u32, y: u32) -> Result<Option<MapTile>, ArkError> {
        let target_id = zxy_to_tile_id(z, x, y)?;
        self.find_in_directory(&self.root_dir, target_id, z, x, y, 0)
    }

    fn find_in_directory(
        &self,
        dir: &[PmDirEntry],
        target_id: u64,
        z: u8,
        x: u32,
        y: u32,
        depth: usize,
    ) -> Result<Option<MapTile>, ArkError> {
        if dir.is_empty() || depth > MAX_LEAF_DEPTH {
            return Ok(None);
        }
        let idx = dir.partition_point(|e| e.tile_id <= target_id);
        if idx == 0 {
            return Ok(None);
        }
        let cand = dir[idx - 1];

        if cand.run_length == 0 {
            // Leaf directory pointer
            let leaf_off = self.leaf_dirs_offset.saturating_add(cand.offset);
            let raw_leaf = self.source.read_at(leaf_off, cand.length as usize)?;
            let dec_leaf = decompress_pm_bytes(&raw_leaf, self.internal_comp)?;
            let leaf_entries = parse_pmtiles_directory(&dec_leaf)?;
            return self.find_in_directory(&leaf_entries, target_id, z, x, y, depth + 1);
        }

        let run_end = cand.tile_id.saturating_add(u64::from(cand.run_length));
        if target_id < run_end {
            let tile_off = self.tile_data_offset.saturating_add(cand.offset);
            let raw_tile = self.source.read_at(tile_off, cand.length as usize)?;
            let bytes = decompress_pm_bytes(&raw_tile, self.tile_comp)?;
            return Ok(Some(MapTile {
                z,
                x,
                y,
                content_type: self.info.tile_type.content_type(),
                bytes,
            }));
        }

        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use ark_vfs::MemoryArchiveSource;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Write;

    use super::*;

    fn push_varint(out: &mut Vec<u8>, mut val: u64) {
        loop {
            let mut b = (val & 0x7F) as u8;
            val >>= 7;
            if val != 0 {
                b |= 0x80;
            }
            out.push(b);
            if val == 0 {
                break;
            }
        }
    }

    fn gzip_bytes(data: &[u8]) -> Vec<u8> {
        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(data).expect("gzip write");
        enc.finish().expect("gzip finish")
    }

    fn build_synthetic_pmtiles_v3() -> Vec<u8> {
        // Two tiles: (0,0,0) -> id 0, and (2,2,1) -> id = 5 + hilbert(2,2,1)
        let id_b = zxy_to_tile_id(2, 2, 1).expect("valid zxy");
        let tile_a_gz = gzip_bytes(b"MVT_WORLD_ROOT_TILE");
        let tile_b_gz = gzip_bytes(b"MVT_CAUCASUS_REGION_TILE");

        let mut raw_dir = Vec::new();
        push_varint(&mut raw_dir, 2); // 2 entries
        // tile_id deltas: 0, id_b - 0
        push_varint(&mut raw_dir, 0);
        push_varint(&mut raw_dir, id_b);
        // run_lengths: 1, 1
        push_varint(&mut raw_dir, 1);
        push_varint(&mut raw_dir, 1);
        // lengths
        push_varint(&mut raw_dir, tile_a_gz.len() as u64);
        push_varint(&mut raw_dir, tile_b_gz.len() as u64);
        // offsets: entry 0 = offset 0 -> varint(1); entry 1 contiguous -> varint(0)
        push_varint(&mut raw_dir, 1);
        push_varint(&mut raw_dir, 0);

        let root_dir_gz = gzip_bytes(&raw_dir);
        let meta_gz = gzip_bytes(br#"{"attribution":"OpenStreetMap contributors"}"#);

        let mut file = vec![0u8; PMTILES_HEADER_BYTES];
        let root_off = file.len() as u64;
        file.extend_from_slice(&root_dir_gz);
        let meta_off = file.len() as u64;
        file.extend_from_slice(&meta_gz);
        let tile_off = file.len() as u64;
        let tile_bytes_len = (tile_a_gz.len() + tile_b_gz.len()) as u64;
        file.extend_from_slice(&tile_a_gz);
        file.extend_from_slice(&tile_b_gz);

        file[0..7].copy_from_slice(PMTILES_MAGIC);
        file[7] = PMTILES_V3;
        file[8..16].copy_from_slice(&root_off.to_le_bytes());
        file[16..24].copy_from_slice(&(root_dir_gz.len() as u64).to_le_bytes());
        file[24..32].copy_from_slice(&meta_off.to_le_bytes());
        file[32..40].copy_from_slice(&(meta_gz.len() as u64).to_le_bytes());
        file[56..64].copy_from_slice(&tile_off.to_le_bytes());
        file[64..72].copy_from_slice(&tile_bytes_len.to_le_bytes());
        file[72..80].copy_from_slice(&2u64.to_le_bytes());
        file[96] = 1; // clustered
        file[97] = 2; // internal gzip
        file[98] = 2; // tile gzip
        file[99] = 1; // MVT
        file[100] = 0;
        file[101] = 14;
        file[102..106].copy_from_slice(&(-1800000000i32).to_le_bytes());
        file[106..110].copy_from_slice(&(-850000000i32).to_le_bytes());
        file[110..114].copy_from_slice(&(1800000000i32).to_le_bytes());
        file[114..118].copy_from_slice(&(850000000i32).to_le_bytes());
        file[118] = 5;
        file[119..123].copy_from_slice(&(498_671_000i32).to_le_bytes());
        file[123..127].copy_from_slice(&(404_093_000i32).to_le_bytes());

        file
    }

    #[test]
    fn hilbert_zxy_matches_pmtiles_v3_reference_values() {
        assert_eq!(zxy_to_tile_id(0, 0, 0).expect("z0"), 0);
        assert_eq!(zxy_to_tile_id(1, 0, 0).expect("z1"), 1);
        assert_eq!(zxy_to_tile_id(1, 0, 1).expect("z1"), 2);
        assert_eq!(zxy_to_tile_id(1, 1, 1).expect("z1"), 3);
        assert_eq!(zxy_to_tile_id(1, 1, 0).expect("z1"), 4);
        assert_eq!(zxy_to_tile_id(2, 0, 0).expect("z2"), 5);
    }

    #[test]
    fn reads_pmtiles_v3_header_metadata_and_hilbert_vector_tiles_zero_copy() {
        let bytes = build_synthetic_pmtiles_v3();
        let map_id = PackageId::parse("maps.caucasus").expect("valid id");
        let src = Arc::new(MemoryArchiveSource::new(bytes));

        let reader = PmTilesReader::open_source(map_id, src).expect("open pmtiles v3");
        assert_eq!(reader.info().tile_type, PmTileType::Mvt);
        assert_eq!(reader.info().max_zoom, 14);
        assert!((reader.info().bounds.center_lat - 40.4093).abs() < 0.0001);
        assert!(
            reader
                .read_metadata_json()
                .expect("meta json")
                .contains("OpenStreetMap")
        );

        let root_tile = reader
            .read_tile(0, 0, 0)
            .expect("read z0")
            .expect("tile exists");
        assert_eq!(root_tile.bytes, b"MVT_WORLD_ROOT_TILE");
        assert_eq!(root_tile.content_type, "application/vnd.mapbox-vector-tile");

        let region_tile = reader
            .read_tile(2, 2, 1)
            .expect("read z2")
            .expect("tile exists");
        assert_eq!(region_tile.bytes, b"MVT_CAUCASUS_REGION_TILE");

        assert!(reader.read_tile(3, 7, 7).expect("missing tile").is_none());
    }
}
