#![no_std]

//! Compact `#![no_std]` binary container & dual-mode runtime for `.arkmicro` packages,
//! designed for SD-card knowledge vaults on ESP32-class microcontrollers (< 48 KiB SRAM).

pub mod container;
pub mod lzss;
pub mod portal;

pub use container::{
    DecodedMicroArticle, MicroBlockDevice, MicroCatalogHit, MicroVaultReader, contains_folded,
    decode_article_frame,
};
pub use lzss::{LZSS_MAX_MATCH, LZSS_MIN_MATCH, LZSS_WINDOW_SIZE, lzss_compress, lzss_decompress};
pub use portal::{MicroDisplayPage, paginate_for_screen, render_portal_html_into};

pub const MICRO_MAGIC: [u8; 4] = *b"ARKM";
pub const MICRO_FORMAT_VERSION: u16 = 1;
pub const HEADER_SIZE: usize = 32;
pub const INDEX_RECORD_SIZE: usize = 24;

/// Header flag bit 0: payloads with `compressed_len < uncompressed_len` are LZSS-compressed.
pub const MICRO_FLAG_LZSS: u16 = 0x0001;
/// Header flag bit 1: sequential title/slug catalog table sits between index records and payloads.
pub const MICRO_FLAG_CATALOG: u16 = 0x0002;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicroError {
    BufferTooSmall,
    InvalidMagic,
    UnsupportedVersion(u16),
    InvalidOffsets,
    CorruptPayload,
    InvalidUtf8,
}

/// Fixed 32-byte little-endian header placed at offset 0 of every `.arkmicro` file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MicroHeader {
    pub version: u16,
    pub flags: u16,
    pub entry_count: u32,
    pub index_offset: u64,
    pub payload_offset: u64,
    pub content_crc32: u32,
    pub reserved: u32,
}

impl MicroHeader {
    pub const fn new(
        flags: u16,
        entry_count: u32,
        index_offset: u64,
        payload_offset: u64,
        content_crc32: u32,
    ) -> Self {
        Self {
            version: MICRO_FORMAT_VERSION,
            flags,
            entry_count,
            index_offset,
            payload_offset,
            content_crc32,
            reserved: 0,
        }
    }

    pub fn encode(&self) -> [u8; HEADER_SIZE] {
        let mut out = [0u8; HEADER_SIZE];
        out[0..4].copy_from_slice(&MICRO_MAGIC);
        out[4..6].copy_from_slice(&self.version.to_le_bytes());
        out[6..8].copy_from_slice(&self.flags.to_le_bytes());
        out[8..12].copy_from_slice(&self.entry_count.to_le_bytes());
        out[12..20].copy_from_slice(&self.index_offset.to_le_bytes());
        out[20..28].copy_from_slice(&self.payload_offset.to_le_bytes());
        out[28..32].copy_from_slice(&self.content_crc32.to_le_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, MicroError> {
        if bytes.len() < HEADER_SIZE {
            return Err(MicroError::BufferTooSmall);
        }
        if bytes[0..4] != MICRO_MAGIC {
            return Err(MicroError::InvalidMagic);
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != MICRO_FORMAT_VERSION {
            return Err(MicroError::UnsupportedVersion(version));
        }
        let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
        let entry_count = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        let index_offset = u64::from_le_bytes([
            bytes[12], bytes[13], bytes[14], bytes[15], bytes[16], bytes[17], bytes[18], bytes[19],
        ]);
        let payload_offset = u64::from_le_bytes([
            bytes[20], bytes[21], bytes[22], bytes[23], bytes[24], bytes[25], bytes[26], bytes[27],
        ]);
        let content_crc32 = u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]);

        let index_bytes = u64::from(entry_count).saturating_mul(INDEX_RECORD_SIZE as u64);
        if index_offset < HEADER_SIZE as u64
            || payload_offset < index_offset.saturating_add(index_bytes)
        {
            return Err(MicroError::InvalidOffsets);
        }

        Ok(Self {
            version,
            flags,
            entry_count,
            index_offset,
            payload_offset,
            content_crc32,
            reserved: 0,
        })
    }
}

/// Fixed 24-byte sorted index record enabling zero-heap binary search directly over SD blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MicroIndexRecord {
    pub key_hash64: u64,
    pub payload_rel_offset: u64,
    pub compressed_len: u32,
    pub uncompressed_len: u32,
}

impl MicroIndexRecord {
    pub fn encode(&self) -> [u8; INDEX_RECORD_SIZE] {
        let mut out = [0u8; INDEX_RECORD_SIZE];
        out[0..8].copy_from_slice(&self.key_hash64.to_le_bytes());
        out[8..16].copy_from_slice(&self.payload_rel_offset.to_le_bytes());
        out[16..20].copy_from_slice(&self.compressed_len.to_le_bytes());
        out[20..24].copy_from_slice(&self.uncompressed_len.to_le_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, MicroError> {
        if bytes.len() < INDEX_RECORD_SIZE {
            return Err(MicroError::BufferTooSmall);
        }
        Ok(Self {
            key_hash64: u64::from_le_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]),
            payload_rel_offset: u64::from_le_bytes([
                bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14],
                bytes[15],
            ]),
            compressed_len: u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]),
            uncompressed_len: u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
        })
    }
}

/// Deterministic FNV-1a 64-bit hash (ASCII case-folded) for fast zero-allocation lookup keys.
pub fn hash_lookup_key(key: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in key.bytes() {
        let folded = byte.to_ascii_lowercase();
        hash ^= u64::from(folded);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Compact `#![no_std]` IEEE 802.3 CRC-32 incremental update (4-bit Sarwate nibble table = 64 B flash).
pub const fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    const NIBBLE_TABLE: [u32; 16] = [
        0x0000_0000,
        0x1DB7_1064,
        0x3B6E_20C8,
        0x26D9_30AC,
        0x76DC_4190,
        0x6B6B_51F4,
        0x4DB2_6158,
        0x5005_713C,
        0xEDB8_8320,
        0xF00F_9344,
        0xD6D6_A3E8,
        0xCB61_B38C,
        0x9B64_C2B0,
        0x86D3_D2D4,
        0xA00A_E278,
        0xBDBDF21C,
    ];
    let mut i = 0usize;
    while i < data.len() {
        let b = data[i];
        crc = (crc >> 4) ^ NIBBLE_TABLE[((crc as u8 ^ b) & 0x0F) as usize];
        crc = (crc >> 4) ^ NIBBLE_TABLE[((crc as u8 ^ (b >> 4)) & 0x0F) as usize];
        i += 1;
    }
    crc
}

pub const fn crc32_compute(data: &[u8]) -> u32 {
    !crc32_update(0xFFFF_FFFF, data)
}

/// Zero-allocation binary search across a contiguous slice of encoded 24-byte records.
pub fn find_record_by_hash(
    index_table_bytes: &[u8],
    target_hash: u64,
) -> Result<Option<MicroIndexRecord>, MicroError> {
    if !index_table_bytes.len().is_multiple_of(INDEX_RECORD_SIZE) {
        return Err(MicroError::BufferTooSmall);
    }
    let count = index_table_bytes.len() / INDEX_RECORD_SIZE;
    let mut low = 0usize;
    let mut high = count;

    while low < high {
        let mid = low + (high - low) / 2;
        let start = mid * INDEX_RECORD_SIZE;
        let rec = MicroIndexRecord::decode(&index_table_bytes[start..start + INDEX_RECORD_SIZE])?;
        if rec.key_hash64 == target_hash {
            return Ok(Some(rec));
        } else if rec.key_hash64 < target_hash {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_roundtrip_and_validation() {
        let hdr = MicroHeader::new(0x01, 2, 32, 32 + 48, 0xCAFE_BABE);
        let bytes = hdr.encode();
        let decoded = MicroHeader::decode(&bytes).expect("valid header");
        assert_eq!(hdr, decoded);

        let mut bad_magic = bytes;
        bad_magic[0] = b'X';
        assert_eq!(
            MicroHeader::decode(&bad_magic),
            Err(MicroError::InvalidMagic)
        );

        let bad_offsets = MicroHeader::new(0, 10, 32, 40, 0).encode();
        assert_eq!(
            MicroHeader::decode(&bad_offsets),
            Err(MicroError::InvalidOffsets)
        );
    }

    #[test]
    fn zero_alloc_binary_search_finds_entry() {
        let h_water = hash_lookup_key("Water Filtration");
        let h_solar = hash_lookup_key("Solar Cell");
        let (first, second) = if h_water <= h_solar {
            (h_water, h_solar)
        } else {
            (h_solar, h_water)
        };

        let r1 = MicroIndexRecord {
            key_hash64: first,
            payload_rel_offset: 0,
            compressed_len: 120,
            uncompressed_len: 300,
        };
        let r2 = MicroIndexRecord {
            key_hash64: second,
            payload_rel_offset: 120,
            compressed_len: 240,
            uncompressed_len: 600,
        };

        let mut table = [0u8; INDEX_RECORD_SIZE * 2];
        table[0..INDEX_RECORD_SIZE].copy_from_slice(&r1.encode());
        table[INDEX_RECORD_SIZE..].copy_from_slice(&r2.encode());

        let found = find_record_by_hash(&table, hash_lookup_key("water filtration"))
            .expect("valid table")
            .expect("record exists");
        assert_eq!(found.key_hash64, h_water);
        assert_eq!(
            find_record_by_hash(&table, hash_lookup_key("nonexistent")),
            Ok(None)
        );
    }

    #[test]
    fn lzss_roundtrip_and_cyrillic_eink_paginator_work_in_no_std() {
        let sample = b"ARK Offline Knowledge Ecosystem! Water filtration and boiling: boil water for 60 seconds. Water filtration removes sediment; boiling water neutralizes pathogens.";
        let mut comp = [0u8; 256];
        let clen = lzss_compress(sample, &mut comp).expect("compress");
        assert!(clen < sample.len());

        let mut decomp = [0u8; 256];
        let dlen = lzss_decompress(&comp[..clen], &mut decomp).expect("decompress");
        assert_eq!(&decomp[..dlen], sample);
        assert_eq!(crc32_compute(b"123456789"), 0xCBF4_3926);

        let ru_text = "Очистка воды в полевых условиях: фильтрация через уголь и кипячение не менее одной минуты для полной безопасности.";
        assert!(contains_folded(ru_text, "ФИЛЬТРАЦИЯ"));

        let p0 = paginate_for_screen(ru_text, 24, 2, 0);
        assert!(p0.total_pages >= 2);
        let slice0 = &ru_text[p0.byte_start..p0.byte_end];
        assert!(slice0.starts_with("Очистка"));
    }
}
