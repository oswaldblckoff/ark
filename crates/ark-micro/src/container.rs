//! `#![no_std]` SD-card / Flash block device reader for `.arkmicro` v1 containers.
//!
//! Binary layout:
//! - `[0 .. 32)`: `MicroHeader`
//! - `[index_offset .. index_offset + entry_count * 24)`: sorted `MicroIndexRecord` array
//! - `[catalog_offset .. payload_offset)` (when `MICRO_FLAG_CATALOG` is set):
//!   sequential catalog records: `[key_hash64: u64][slug_len: u8][title_len: u8][slug][title]`
//! - `[payload_offset .. EOF)`: compressed or raw entry frames:
//!   uncompressed frame layout: `[slug_len: u8][title_len: u16 LE][slug][title][body UTF-8]`

use core::str;

use crate::lzss::lzss_decompress;
use crate::{
    HEADER_SIZE, INDEX_RECORD_SIZE, MICRO_FLAG_CATALOG, MICRO_FLAG_LZSS, MicroError, MicroHeader,
    MicroIndexRecord, crc32_update, hash_lookup_key,
};

/// Minimal random-access read trait implementable over SPI SD-card sectors, QSPI flash, or `&[u8]`.
pub trait MicroBlockDevice {
    fn size_bytes(&self) -> u64;
    fn read_exact_at(&self, offset: u64, dst: &mut [u8]) -> Result<(), MicroError>;
}

impl MicroBlockDevice for &[u8] {
    fn size_bytes(&self) -> u64 {
        self.len() as u64
    }

    fn read_exact_at(&self, offset: u64, dst: &mut [u8]) -> Result<(), MicroError> {
        let start = usize::try_from(offset).map_err(|_| MicroError::InvalidOffsets)?;
        let end = start
            .checked_add(dst.len())
            .ok_or(MicroError::InvalidOffsets)?;
        if end > self.len() {
            return Err(MicroError::BufferTooSmall);
        }
        dst.copy_from_slice(&self[start..end]);
        Ok(())
    }
}

/// Zero-copy decoded article slices borrowing caller-provided `work_buf`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodedMicroArticle<'a> {
    pub slug: &'a str,
    pub title: &'a str,
    pub body: &'a str,
}

/// Lightweight catalog hit yielded during streaming title/slug search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MicroCatalogHit<'a> {
    pub key_hash64: u64,
    pub slug: &'a str,
    pub title: &'a str,
}

pub fn decode_article_frame(frame: &[u8]) -> Result<DecodedMicroArticle<'_>, MicroError> {
    if frame.len() < 3 {
        return Err(MicroError::CorruptPayload);
    }
    let slug_len = usize::from(frame[0]);
    let title_len = usize::from(u16::from_le_bytes([frame[1], frame[2]]));
    let slug_end = 3usize
        .checked_add(slug_len)
        .ok_or(MicroError::CorruptPayload)?;
    let title_end = slug_end
        .checked_add(title_len)
        .ok_or(MicroError::CorruptPayload)?;
    if title_end > frame.len() {
        return Err(MicroError::CorruptPayload);
    }

    let slug = str::from_utf8(&frame[3..slug_end]).map_err(|_| MicroError::InvalidUtf8)?;
    let title = str::from_utf8(&frame[slug_end..title_end]).map_err(|_| MicroError::InvalidUtf8)?;
    let body = str::from_utf8(&frame[title_end..]).map_err(|_| MicroError::InvalidUtf8)?;

    Ok(DecodedMicroArticle { slug, title, body })
}

/// Zero-heap `.arkmicro` container reader operating in < 48 KiB total SRAM.
#[derive(Debug, Clone, Copy)]
pub struct MicroVaultReader<D: MicroBlockDevice> {
    device: D,
    header: MicroHeader,
}

impl<D: MicroBlockDevice> MicroVaultReader<D> {
    pub fn open(device: D) -> Result<Self, MicroError> {
        if device.size_bytes() < HEADER_SIZE as u64 {
            return Err(MicroError::BufferTooSmall);
        }
        let mut hdr_bytes = [0u8; HEADER_SIZE];
        device.read_exact_at(0, &mut hdr_bytes)?;
        let header = MicroHeader::decode(&hdr_bytes)?;
        if header.payload_offset > device.size_bytes() {
            return Err(MicroError::InvalidOffsets);
        }
        Ok(Self { device, header })
    }

    pub const fn header(&self) -> &MicroHeader {
        &self.header
    }

    pub const fn device(&self) -> &D {
        &self.device
    }

    /// Streams everything after the 32-byte header in 256-byte stack blocks to verify `content_crc32`.
    pub fn verify_integrity(&self) -> Result<bool, MicroError> {
        let total = self.device.size_bytes();
        if total < HEADER_SIZE as u64 {
            return Err(MicroError::BufferTooSmall);
        }
        let mut crc = 0xFFFF_FFFFu32;
        let mut pos = HEADER_SIZE as u64;
        let mut chunk = [0u8; 256];
        while pos < total {
            let take = usize::try_from((total - pos).min(256)).unwrap_or(256);
            self.device.read_exact_at(pos, &mut chunk[..take])?;
            crc = crc32_update(crc, &chunk[..take]);
            pos += take as u64;
        }
        Ok((!crc) == self.header.content_crc32)
    }

    /// Performs `O(log N)` binary search directly on the block device without loading the index table.
    pub fn find_record_on_device(
        &self,
        target_hash: u64,
    ) -> Result<Option<MicroIndexRecord>, MicroError> {
        let mut low = 0u32;
        let mut high = self.header.entry_count;
        let mut rec_buf = [0u8; INDEX_RECORD_SIZE];

        while low < high {
            let mid = low + (high - low) / 2;
            let off = self
                .header
                .index_offset
                .saturating_add(u64::from(mid) * INDEX_RECORD_SIZE as u64);
            self.device.read_exact_at(off, &mut rec_buf)?;
            let rec = MicroIndexRecord::decode(&rec_buf)?;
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

    /// Reads and decompresses a record using `scratch_compressed` and `out_uncompressed` caller buffers.
    pub fn read_record<'a>(
        &self,
        rec: &MicroIndexRecord,
        scratch_compressed: &mut [u8],
        out_uncompressed: &'a mut [u8],
    ) -> Result<DecodedMicroArticle<'a>, MicroError> {
        let comp_len =
            usize::try_from(rec.compressed_len).map_err(|_| MicroError::InvalidOffsets)?;
        let uncomp_len =
            usize::try_from(rec.uncompressed_len).map_err(|_| MicroError::InvalidOffsets)?;
        if uncomp_len > out_uncompressed.len() {
            return Err(MicroError::BufferTooSmall);
        }

        let abs_off = self
            .header
            .payload_offset
            .checked_add(rec.payload_rel_offset)
            .ok_or(MicroError::InvalidOffsets)?;

        let is_lzss =
            (self.header.flags & MICRO_FLAG_LZSS) != 0 && rec.compressed_len < rec.uncompressed_len;

        if is_lzss {
            if comp_len > scratch_compressed.len() {
                return Err(MicroError::BufferTooSmall);
            }
            self.device
                .read_exact_at(abs_off, &mut scratch_compressed[..comp_len])?;
            let written = lzss_decompress(
                &scratch_compressed[..comp_len],
                &mut out_uncompressed[..uncomp_len],
            )?;
            if written != uncomp_len {
                return Err(MicroError::CorruptPayload);
            }
        } else {
            if comp_len != uncomp_len {
                return Err(MicroError::CorruptPayload);
            }
            self.device
                .read_exact_at(abs_off, &mut out_uncompressed[..uncomp_len])?;
        }

        decode_article_frame(&out_uncompressed[..uncomp_len])
    }

    /// Looks up an article by slug or title (case-insensitive) in `O(log N)` block reads.
    pub fn lookup_by_key<'a>(
        &self,
        key: &str,
        scratch_compressed: &mut [u8],
        out_uncompressed: &'a mut [u8],
    ) -> Result<Option<DecodedMicroArticle<'a>>, MicroError> {
        let h = hash_lookup_key(key);
        match self.find_record_on_device(h)? {
            Some(rec) => Ok(Some(self.read_record(
                &rec,
                scratch_compressed,
                out_uncompressed,
            )?)),
            None => Ok(None),
        }
    }

    /// Streams the compact Catalog Directory in fixed stack buffers (< 600 B stack) and invokes `on_hit`
    /// for up to `max_hits` entries matching `query` (or all entries if `query` is empty).
    pub fn search_catalog<F>(
        &self,
        query: &str,
        max_hits: usize,
        mut on_hit: F,
    ) -> Result<usize, MicroError>
    where
        F: FnMut(MicroCatalogHit<'_>),
    {
        if (self.header.flags & MICRO_FLAG_CATALOG) == 0 || max_hits == 0 {
            return Ok(0);
        }
        let cat_start = self
            .header
            .index_offset
            .saturating_add(u64::from(self.header.entry_count) * INDEX_RECORD_SIZE as u64);
        let cat_end = self.header.payload_offset;
        if cat_start >= cat_end {
            return Ok(0);
        }

        let mut pos = cat_start;
        let mut hdr = [0u8; 10];
        let mut text_buf = [0u8; 512];
        let mut matched = 0usize;

        while pos + 10 <= cat_end && matched < max_hits {
            self.device.read_exact_at(pos, &mut hdr)?;
            let key_hash64 = u64::from_le_bytes([
                hdr[0], hdr[1], hdr[2], hdr[3], hdr[4], hdr[5], hdr[6], hdr[7],
            ]);
            let slug_len = usize::from(hdr[8]);
            let title_len = usize::from(hdr[9]);
            let var_len = slug_len + title_len;
            pos += 10;

            if pos + (var_len as u64) > cat_end {
                return Err(MicroError::CorruptPayload);
            }
            self.device.read_exact_at(pos, &mut text_buf[..var_len])?;
            pos += var_len as u64;

            let slug =
                str::from_utf8(&text_buf[..slug_len]).map_err(|_| MicroError::InvalidUtf8)?;
            let title = str::from_utf8(&text_buf[slug_len..var_len])
                .map_err(|_| MicroError::InvalidUtf8)?;

            if query.is_empty() || contains_folded(title, query) || contains_folded(slug, query) {
                on_hit(MicroCatalogHit {
                    key_hash64,
                    slug,
                    title,
                });
                matched += 1;
            }
        }

        Ok(matched)
    }
}

/// Zero-allocation case-insensitive substring check supporting ASCII + Cyrillic UTF-8 (`А-Я` / `Ё`).
pub fn contains_folded(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let mut h_iter = haystack.chars();
    loop {
        let saved = h_iter.clone();
        let mut a = saved;
        let mut b = needle.chars();
        let matched = loop {
            match (b.next(), a.next()) {
                (None, _) => break true,
                (Some(_), None) => break false,
                (Some(nc), Some(hc)) => {
                    if fold_char(nc) != fold_char(hc) {
                        break false;
                    }
                }
            }
        };
        if matched {
            return true;
        }
        if h_iter.next().is_none() {
            return false;
        }
    }
}

const fn fold_char(c: char) -> char {
    if c.is_ascii_uppercase() {
        return (c as u8 + 32) as char;
    }
    // Cyrillic capital А (U+0410) .. Я (U+042F) -> а (U+0430) .. я (U+044F)
    let code = c as u32;
    if code >= 0x0410
        && code <= 0x042F
        && let Some(low) = char::from_u32(code + 0x20)
    {
        return low;
    }
    if code == 0x0401 {
        // Ё -> ё
        return '\u{0451}';
    }
    c
}
