use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt;
use std::io::{BufReader, Read};
use std::path::Path;
use std::sync::{Arc, Mutex};

use ark_types::{ArkError, PackageId};
use ark_vfs::{ArchiveSource, FileArchiveSource};

use crate::model::{
    EntrySummary, NormalizedDocument, PackageFormat, PackageMetadata, PackageReader, RawAsset,
    SourceProvenance, derive_document_id,
};
use crate::sanitize::sanitize_and_rewrite_html;

const ZIM_MAGIC: u32 = 0x044D_495A;
const ZIM_HEADER_LEN: usize = 80;
const REDIRECT_MIME_ID: u16 = 0xFFFF;
const LINKTARGET_MIME_ID: u16 = 0xFFFE;
const DELETED_MIME_ID: u16 = 0xFFFD;
const MAX_REDIRECT_HOPS: usize = 8;
/// Hard per-cluster decompression ceiling (32 MiB) preventing decompression bombs.
const MAX_DECOMPRESSED_CLUSTER_BYTES: usize = 32 * 1024 * 1024;
/// Default byte ceiling for the in-memory ZIM decompressed cluster LRU cache (64 MiB).
const DEFAULT_CLUSTER_CACHE_BYTES: usize = 64 * 1024 * 1024;

struct CachedCluster {
    bytes: Arc<Vec<u8>>,
    last_used: u64,
}

struct ClusterCacheInner {
    entries: HashMap<u32, CachedCluster>,
    total_bytes: usize,
    max_bytes: usize,
    clock: u64,
    hits: u64,
    misses: u64,
}

struct ClusterLruCache(Mutex<ClusterCacheInner>);

impl ClusterLruCache {
    fn new(max_bytes: usize) -> Self {
        Self(Mutex::new(ClusterCacheInner {
            entries: HashMap::new(),
            total_bytes: 0,
            max_bytes,
            clock: 0,
            hits: 0,
            misses: 0,
        }))
    }

    fn get(&self, cluster_num: u32) -> Option<Arc<Vec<u8>>> {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.clock = inner.clock.wrapping_add(1);
        let tick = inner.clock;
        if let Some(entry) = inner.entries.get_mut(&cluster_num) {
            entry.last_used = tick;
            let bytes = Arc::clone(&entry.bytes);
            inner.hits = inner.hits.saturating_add(1);
            Some(bytes)
        } else {
            None
        }
    }

    fn record_miss(&self) {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.misses = inner.misses.saturating_add(1);
    }

    fn evict_over_budget(inner: &mut ClusterCacheInner) {
        if inner.max_bytes == 0 {
            inner.entries.clear();
            inner.total_bytes = 0;
            return;
        }
        while inner.total_bytes > inner.max_bytes {
            let Some((&lru_key, _)) = inner.entries.iter().min_by_key(|(_, v)| v.last_used) else {
                inner.total_bytes = 0;
                break;
            };
            if let Some(removed) = inner.entries.remove(&lru_key) {
                inner.total_bytes = inner.total_bytes.saturating_sub(removed.bytes.len());
            }
        }
    }

    fn insert(&self, cluster_num: u32, bytes: Arc<Vec<u8>>) {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let len = bytes.len();
        if inner.max_bytes == 0 || len > inner.max_bytes {
            return;
        }
        if let Some(old) = inner.entries.remove(&cluster_num) {
            inner.total_bytes = inner.total_bytes.saturating_sub(old.bytes.len());
        }
        inner.clock = inner.clock.wrapping_add(1);
        let tick = inner.clock;
        inner.total_bytes = inner.total_bytes.saturating_add(len);
        inner.entries.insert(
            cluster_num,
            CachedCluster {
                bytes,
                last_used: tick,
            },
        );
        Self::evict_over_budget(&mut inner);
    }

    fn set_max_bytes(&self, new_max: usize) {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.max_bytes = new_max;
        Self::evict_over_budget(&mut inner);
    }

    fn stats(&self) -> (u64, u64, usize) {
        let inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        (inner.hits, inner.misses, inner.total_bytes)
    }
}

#[derive(Debug, Clone)]
struct ZimHeader {
    major_version: u16,
    entry_count: u32,
    cluster_count: u32,
    url_ptr_pos: u64,
    cluster_ptr_pos: u64,
    main_page: Option<u32>,
    checksum_pos: u64,
}

#[derive(Debug, Clone)]
enum ZimEntryPayload {
    Content { cluster_num: u32, blob_num: u32 },
    Redirect { target_index: u32 },
    Special,
}

#[derive(Debug, Clone)]
struct ZimDirEntry {
    mime_id: u16,
    namespace: u8,
    url: String,
    title: String,
    payload: ZimEntryPayload,
}

/// Bounded streaming `std::io::Read` adapter over `ArchiveSource::read_at`.
struct ArchiveStreamReader<'a> {
    source: &'a dyn ArchiveSource,
    pos: u64,
    end: u64,
}

impl<'a> ArchiveStreamReader<'a> {
    fn new(source: &'a dyn ArchiveSource, start: u64, end: u64) -> Self {
        Self {
            source,
            pos: start,
            end,
        }
    }
}

impl Read for ArchiveStreamReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.end || buf.is_empty() {
            return Ok(0);
        }
        let remaining = usize::try_from(self.end - self.pos).unwrap_or(usize::MAX);
        let to_read = buf
            .len()
            .min(remaining)
            .min(self.source.max_read_bytes())
            .min(64 * 1024);
        let chunk = self
            .source
            .read_at(self.pos, to_read)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        let n = chunk.len();
        buf[..n].copy_from_slice(&chunk);
        self.pos = self.pos.saturating_add(n as u64);
        Ok(n)
    }
}

/// Zero-copy OpenZIM (v5 and v6) archive reader performing `O(log N)` offset lookups via `ark-vfs`
/// with a RAM-budgeted LRU cache for decompressed LZMA2/Zstd clusters.
pub struct ZimPackageReader {
    source: Arc<dyn ArchiveSource>,
    header: ZimHeader,
    mime_types: Vec<String>,
    metadata: PackageMetadata,
    cluster_cache: ClusterLruCache,
}

impl fmt::Debug for ZimPackageReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (hits, misses, cached_bytes) = self.cluster_cache.stats();
        f.debug_struct("ZimPackageReader")
            .field("metadata", &self.metadata)
            .field("major_version", &self.header.major_version)
            .field("mime_count", &self.mime_types.len())
            .field("cache_hits", &hits)
            .field("cache_misses", &misses)
            .field("cache_bytes", &cached_bytes)
            .finish()
    }
}

impl ZimPackageReader {
    pub fn open_file(package_id: PackageId, path: impl AsRef<Path>) -> Result<Self, ArkError> {
        let source = Arc::new(FileArchiveSource::open(path)?);
        Self::open_source(package_id, source)
    }

    pub fn open_source(
        package_id: PackageId,
        source: Arc<dyn ArchiveSource>,
    ) -> Result<Self, ArkError> {
        let archive_bytes = source.size_bytes();
        if archive_bytes < ZIM_HEADER_LEN as u64 {
            return Err(ArkError::CorruptArchive {
                format: "zim",
                reason: "file smaller than 80-byte ZIM header".into(),
            });
        }

        let hdr_bytes = source.read_at(0, ZIM_HEADER_LEN)?;
        let magic = u32::from_le_bytes([hdr_bytes[0], hdr_bytes[1], hdr_bytes[2], hdr_bytes[3]]);
        if magic != ZIM_MAGIC {
            return Err(ArkError::CorruptArchive {
                format: "zim",
                reason: format!("invalid ZIM magic 0x{magic:08X}"),
            });
        }

        let major_version = u16::from_le_bytes([hdr_bytes[4], hdr_bytes[5]]);
        if major_version != 5 && major_version != 6 {
            return Err(ArkError::UnsupportedFormat {
                format: "zim",
                detail: format!("ZIM major version {major_version} (expected 5 or 6)"),
            });
        }

        let entry_count =
            u32::from_le_bytes([hdr_bytes[24], hdr_bytes[25], hdr_bytes[26], hdr_bytes[27]]);
        let cluster_count =
            u32::from_le_bytes([hdr_bytes[28], hdr_bytes[29], hdr_bytes[30], hdr_bytes[31]]);
        let url_ptr_pos = u64::from_le_bytes([
            hdr_bytes[32],
            hdr_bytes[33],
            hdr_bytes[34],
            hdr_bytes[35],
            hdr_bytes[36],
            hdr_bytes[37],
            hdr_bytes[38],
            hdr_bytes[39],
        ]);
        let cluster_ptr_pos = u64::from_le_bytes([
            hdr_bytes[48],
            hdr_bytes[49],
            hdr_bytes[50],
            hdr_bytes[51],
            hdr_bytes[52],
            hdr_bytes[53],
            hdr_bytes[54],
            hdr_bytes[55],
        ]);
        let mime_list_pos = u64::from_le_bytes([
            hdr_bytes[56],
            hdr_bytes[57],
            hdr_bytes[58],
            hdr_bytes[59],
            hdr_bytes[60],
            hdr_bytes[61],
            hdr_bytes[62],
            hdr_bytes[63],
        ]);
        let raw_main =
            u32::from_le_bytes([hdr_bytes[64], hdr_bytes[65], hdr_bytes[66], hdr_bytes[67]]);
        let main_page = if raw_main == u32::MAX {
            None
        } else {
            Some(raw_main)
        };
        let checksum_pos = u64::from_le_bytes([
            hdr_bytes[72],
            hdr_bytes[73],
            hdr_bytes[74],
            hdr_bytes[75],
            hdr_bytes[76],
            hdr_bytes[77],
            hdr_bytes[78],
            hdr_bytes[79],
        ]);

        let mime_types = Self::read_mime_table(source.as_ref(), mime_list_pos, archive_bytes)?;
        let header = ZimHeader {
            major_version,
            entry_count,
            cluster_count,
            url_ptr_pos,
            cluster_ptr_pos,
            main_page,
            checksum_pos: checksum_pos.min(archive_bytes),
        };

        let mut reader = Self {
            source,
            header,
            mime_types,
            cluster_cache: ClusterLruCache::new(DEFAULT_CLUSTER_CACHE_BYTES),
            metadata: PackageMetadata {
                package_id: package_id.clone(),
                format: PackageFormat::Zim,
                title: package_id.as_str().to_owned(),
                language: None,
                license: None,
                creator: None,
                entry_count,
                main_entry_path: None,
                archive_bytes,
            },
        };

        // Populate lightweight metadata directly from ZIM 'M' namespace without scanning content.
        if let Some(title) = reader.read_meta_string("Title") {
            reader.metadata.title = title;
        }
        reader.metadata.language = reader.read_meta_string("Language");
        reader.metadata.license = reader.read_meta_string("License");
        reader.metadata.creator = reader.read_meta_string("Creator");
        if let Some(main_idx) = reader.header.main_page
            && let Ok(entry) = reader.read_entry_by_index(main_idx)
        {
            reader.metadata.main_entry_path =
                Some(Self::format_entry_path(entry.namespace, &entry.url));
        }

        Ok(reader)
    }

    /// Returns `(hits, misses, cached_bytes)` for the decompressed cluster LRU cache.
    pub fn cluster_cache_stats(&self) -> (u64, u64, usize) {
        self.cluster_cache.stats()
    }

    fn read_mime_table(
        source: &dyn ArchiveSource,
        mime_list_pos: u64,
        archive_bytes: u64,
    ) -> Result<Vec<String>, ArkError> {
        if mime_list_pos >= archive_bytes {
            return Err(ArkError::CorruptArchive {
                format: "zim",
                reason: "mimeListPos exceeds archive size".into(),
            });
        }
        let max_window = usize::try_from((archive_bytes - mime_list_pos).min(8192)).unwrap_or(8192);
        let buf = source.read_at(mime_list_pos, max_window)?;
        let mut mimes = Vec::new();
        let mut pos = 0usize;
        while pos < buf.len() {
            let Some(rel_nul) = buf[pos..].iter().position(|&b| b == 0) else {
                return Err(ArkError::CorruptArchive {
                    format: "zim",
                    reason: "unterminated MIME list".into(),
                });
            };
            if rel_nul == 0 {
                return Ok(mimes);
            }
            let mime = String::from_utf8_lossy(&buf[pos..pos + rel_nul]).into_owned();
            mimes.push(mime);
            pos += rel_nul + 1;
        }
        Err(ArkError::CorruptArchive {
            format: "zim",
            reason: "MIME table missing empty terminator".into(),
        })
    }

    fn format_entry_path(namespace: u8, url: &str) -> String {
        if namespace == b'C' {
            url.to_owned()
        } else {
            format!("{}/{url}", char::from(namespace))
        }
    }

    fn read_u64_at(&self, offset: u64) -> Result<u64, ArkError> {
        let b = self.source.read_at(offset, 8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn read_entry_by_index(&self, index: u32) -> Result<ZimDirEntry, ArkError> {
        if index >= self.header.entry_count {
            return Err(ArkError::CorruptArchive {
                format: "zim",
                reason: format!("entry index {index} out of bounds"),
            });
        }
        let ptr_offset = self
            .header
            .url_ptr_pos
            .saturating_add(u64::from(index).saturating_mul(8));
        let entry_offset = self.read_u64_at(ptr_offset)?;
        let archive_bytes = self.source.size_bytes();
        if entry_offset + 12 > archive_bytes {
            return Err(ArkError::CorruptArchive {
                format: "zim",
                reason: "directory entry offset out of bounds".into(),
            });
        }

        let window = usize::try_from((archive_bytes - entry_offset).min(2048)).unwrap_or(2048);
        let b = self.source.read_at(entry_offset, window)?;
        let mime_id = u16::from_le_bytes([b[0], b[1]]);
        let _param_len = b[2];
        let namespace = b[3];

        let (payload, str_start) = if mime_id == REDIRECT_MIME_ID {
            let target_index = u32::from_le_bytes([b[8], b[9], b[10], b[11]]);
            (ZimEntryPayload::Redirect { target_index }, 12usize)
        } else if mime_id == LINKTARGET_MIME_ID || mime_id == DELETED_MIME_ID {
            (ZimEntryPayload::Special, 12usize)
        } else {
            if b.len() < 16 {
                return Err(ArkError::CorruptArchive {
                    format: "zim",
                    reason: "truncated content directory entry".into(),
                });
            }
            let cluster_num = u32::from_le_bytes([b[8], b[9], b[10], b[11]]);
            let blob_num = u32::from_le_bytes([b[12], b[13], b[14], b[15]]);
            (
                ZimEntryPayload::Content {
                    cluster_num,
                    blob_num,
                },
                16usize,
            )
        };

        let rest = &b[str_start..];
        let Some(url_end) = rest.iter().position(|&ch| ch == 0) else {
            return Err(ArkError::CorruptArchive {
                format: "zim",
                reason: "unterminated entry URL string".into(),
            });
        };
        let url = String::from_utf8_lossy(&rest[..url_end]).into_owned();
        let after_url = &rest[url_end + 1..];
        let Some(title_end) = after_url.iter().position(|&ch| ch == 0) else {
            return Err(ArkError::CorruptArchive {
                format: "zim",
                reason: "unterminated entry title string".into(),
            });
        };
        let raw_title = String::from_utf8_lossy(&after_url[..title_end]).into_owned();
        let title = if raw_title.is_empty() {
            url.clone()
        } else {
            raw_title
        };

        Ok(ZimDirEntry {
            mime_id,
            namespace,
            url,
            title,
            payload,
        })
    }

    fn binary_search_ns_url(
        &self,
        target_ns: u8,
        target_url: &str,
    ) -> Result<Option<ZimDirEntry>, ArkError> {
        let mut low = 0u32;
        let mut high = self.header.entry_count;
        while low < high {
            let mid = low + (high - low) / 2;
            let entry = self.read_entry_by_index(mid)?;
            let cmp = entry
                .namespace
                .cmp(&target_ns)
                .then_with(|| entry.url.as_bytes().cmp(target_url.as_bytes()));
            match cmp {
                Ordering::Equal => return Ok(Some(entry)),
                Ordering::Less => low = mid + 1,
                Ordering::Greater => high = mid,
            }
        }
        Ok(None)
    }

    /// Finds the first directory index `>= (target_ns, prefix_url)` in `O(log N)` pointer reads.
    fn lower_bound_ns_url(&self, target_ns: u8, prefix_url: &str) -> Result<u32, ArkError> {
        let mut low = 0u32;
        let mut high = self.header.entry_count;
        while low < high {
            let mid = low + (high - low) / 2;
            let entry = self.read_entry_by_index(mid)?;
            let cmp = entry
                .namespace
                .cmp(&target_ns)
                .then_with(|| entry.url.as_bytes().cmp(prefix_url.as_bytes()));
            if cmp == Ordering::Less {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        Ok(low)
    }

    fn resolve_redirects(
        &self,
        mut entry: ZimDirEntry,
        original_path: &str,
    ) -> Result<ZimDirEntry, ArkError> {
        for _ in 0..MAX_REDIRECT_HOPS {
            match entry.payload {
                ZimEntryPayload::Redirect { target_index } => {
                    entry = self.read_entry_by_index(target_index)?;
                }
                _ => return Ok(entry),
            }
        }
        Err(ArkError::RedirectLoop {
            path: original_path.to_owned(),
        })
    }

    fn lookup_flexible(&self, requested_path: &str) -> Result<ZimDirEntry, ArkError> {
        let clean = requested_path.trim_start_matches('/');
        if clean.is_empty()
            && let Some(ref main_path) = self.metadata.main_entry_path
        {
            return self.lookup_flexible(main_path);
        }

        // Check explicit `<NS>/<url>` prefix first if present.
        if clean.len() > 2 && clean.as_bytes()[1] == b'/' {
            let ns = clean.as_bytes()[0];
            let sub = &clean[2..];
            if let Some(found) = self.binary_search_ns_url(ns, sub)? {
                return self.resolve_redirects(found, clean);
            }
        }

        // Probe unified ZIM v6 'C' namespace, then classic ZIM v5 namespaces.
        for ns in [b'C', b'A', b'I', b'-', b'M'] {
            if let Some(found) = self.binary_search_ns_url(ns, clean)? {
                return self.resolve_redirects(found, clean);
            }
        }

        Err(ArkError::EntryNotFound {
            package: self.metadata.package_id.to_string(),
            path: clean.to_owned(),
        })
    }

    fn read_meta_string(&self, key: &str) -> Option<String> {
        let entry = self.binary_search_ns_url(b'M', key).ok()??;
        let resolved = self.resolve_redirects(entry, key).ok()?;
        let ZimEntryPayload::Content {
            cluster_num,
            blob_num,
        } = resolved.payload
        else {
            return None;
        };
        let bytes = self.read_cluster_blob(cluster_num, blob_num).ok()?;
        let text = String::from_utf8_lossy(&bytes).trim().to_owned();
        if text.is_empty() { None } else { Some(text) }
    }

    fn mime_for_id(&self, mime_id: u16) -> String {
        self.mime_types
            .get(usize::from(mime_id))
            .cloned()
            .unwrap_or_else(|| "application/octet-stream".to_owned())
    }

    fn read_cluster_blob(&self, cluster_num: u32, blob_num: u32) -> Result<Vec<u8>, ArkError> {
        if cluster_num >= self.header.cluster_count {
            return Err(ArkError::CorruptArchive {
                format: "zim",
                reason: format!("cluster index {cluster_num} out of bounds"),
            });
        }
        let ptr_pos = self
            .header
            .cluster_ptr_pos
            .saturating_add(u64::from(cluster_num).saturating_mul(8));
        let cluster_offset = self.read_u64_at(ptr_pos)?;
        let info = self.source.read_at(cluster_offset, 1)?[0];
        let compression = info & 0x0F;
        let extended_offsets = (info & 0x10) != 0;
        let offset_width: usize = if extended_offsets { 8 } else { 4 };
        let data_start = cluster_offset.saturating_add(1);

        match compression {
            0 | 1 => self.read_uncompressed_blob(data_start, offset_width, blob_num),
            4 => {
                if let Some(cached) = self.cluster_cache.get(cluster_num) {
                    return Self::slice_blob_from_buffer(&cached, offset_width, blob_num);
                }
                self.cluster_cache.record_miss();
                let decompressed = Arc::new(self.decompress_xz_cluster(data_start)?);
                self.cluster_cache
                    .insert(cluster_num, Arc::clone(&decompressed));
                Self::slice_blob_from_buffer(&decompressed, offset_width, blob_num)
            }
            5 => {
                if let Some(cached) = self.cluster_cache.get(cluster_num) {
                    return Self::slice_blob_from_buffer(&cached, offset_width, blob_num);
                }
                self.cluster_cache.record_miss();
                let decompressed = Arc::new(self.decompress_zstd_cluster(data_start)?);
                self.cluster_cache
                    .insert(cluster_num, Arc::clone(&decompressed));
                Self::slice_blob_from_buffer(&decompressed, offset_width, blob_num)
            }
            other => Err(ArkError::UnsupportedFormat {
                format: "zim",
                detail: format!("cluster compression algorithm id {other}"),
            }),
        }
    }

    fn read_uncompressed_blob(
        &self,
        data_start: u64,
        offset_width: usize,
        blob_num: u32,
    ) -> Result<Vec<u8>, ArkError> {
        let first_bytes = self.source.read_at(data_start, offset_width)?;
        let first_offset = Self::decode_offset(&first_bytes, offset_width);
        let total_offsets = first_offset / (offset_width as u64);
        if u64::from(blob_num) + 1 >= total_offsets {
            return Err(ArkError::CorruptArchive {
                format: "zim",
                reason: format!("blob index {blob_num} out of bounds"),
            });
        }
        let pair_pos =
            data_start.saturating_add(u64::from(blob_num).saturating_mul(offset_width as u64));
        let pair_bytes = self.source.read_at(pair_pos, offset_width * 2)?;
        let start_rel = Self::decode_offset(&pair_bytes[..offset_width], offset_width);
        let end_rel = Self::decode_offset(&pair_bytes[offset_width..], offset_width);
        if end_rel < start_rel {
            return Err(ArkError::CorruptArchive {
                format: "zim",
                reason: "blob end offset precedes start offset".into(),
            });
        }
        let blob_len = usize::try_from(end_rel - start_rel).map_err(|_| {
            ArkError::DecompressionLimitExceeded {
                limit: MAX_DECOMPRESSED_CLUSTER_BYTES,
            }
        })?;
        self.source
            .read_at(data_start.saturating_add(start_rel), blob_len)
    }

    fn decompress_zstd_cluster(&self, data_start: u64) -> Result<Vec<u8>, ArkError> {
        let stream =
            ArchiveStreamReader::new(self.source.as_ref(), data_start, self.header.checksum_pos);
        let mut decoder = ruzstd::decoding::StreamingDecoder::new(stream).map_err(|e| {
            ArkError::CorruptArchive {
                format: "zim",
                reason: format!("zstd stream error: {e}"),
            }
        })?;
        Self::read_bounded(&mut decoder)
    }

    fn decompress_xz_cluster(&self, data_start: u64) -> Result<Vec<u8>, ArkError> {
        let stream =
            ArchiveStreamReader::new(self.source.as_ref(), data_start, self.header.checksum_pos);
        let mut buf_reader = BufReader::new(stream);
        let mut out = Vec::new();
        lzma_rs::xz_decompress(&mut buf_reader, &mut out).map_err(|e| {
            ArkError::CorruptArchive {
                format: "zim",
                reason: format!("xz stream error: {e}"),
            }
        })?;
        if out.len() > MAX_DECOMPRESSED_CLUSTER_BYTES {
            return Err(ArkError::DecompressionLimitExceeded {
                limit: MAX_DECOMPRESSED_CLUSTER_BYTES,
            });
        }
        Ok(out)
    }

    fn read_bounded(reader: &mut dyn Read) -> Result<Vec<u8>, ArkError> {
        let mut out = Vec::new();
        let mut chunk = [0u8; 16 * 1024];
        loop {
            let n = reader.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            if out.len().saturating_add(n) > MAX_DECOMPRESSED_CLUSTER_BYTES {
                return Err(ArkError::DecompressionLimitExceeded {
                    limit: MAX_DECOMPRESSED_CLUSTER_BYTES,
                });
            }
            out.extend_from_slice(&chunk[..n]);
        }
        Ok(out)
    }

    fn decode_offset(bytes: &[u8], width: usize) -> u64 {
        if width == 8 {
            u64::from_le_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ])
        } else {
            u64::from(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        }
    }

    fn slice_blob_from_buffer(
        buf: &[u8],
        offset_width: usize,
        blob_num: u32,
    ) -> Result<Vec<u8>, ArkError> {
        if buf.len() < offset_width * 2 {
            return Err(ArkError::CorruptArchive {
                format: "zim",
                reason: "decompressed cluster smaller than offset table".into(),
            });
        }
        let first_offset = Self::decode_offset(&buf[..offset_width], offset_width);
        let total_offsets = first_offset / (offset_width as u64);
        if u64::from(blob_num) + 1 >= total_offsets {
            return Err(ArkError::CorruptArchive {
                format: "zim",
                reason: format!("blob index {blob_num} out of bounds in cluster"),
            });
        }
        let idx_pos = usize::try_from(blob_num).unwrap_or(usize::MAX) * offset_width;
        let start = usize::try_from(Self::decode_offset(
            &buf[idx_pos..idx_pos + offset_width],
            offset_width,
        ))
        .unwrap_or(usize::MAX);
        let end = usize::try_from(Self::decode_offset(
            &buf[idx_pos + offset_width..idx_pos + offset_width * 2],
            offset_width,
        ))
        .unwrap_or(usize::MAX);
        if end < start || end > buf.len() {
            return Err(ArkError::CorruptArchive {
                format: "zim",
                reason: "invalid blob slice offsets inside cluster".into(),
            });
        }
        Ok(buf[start..end].to_vec())
    }
}

impl PackageReader for ZimPackageReader {
    fn metadata(&self) -> &PackageMetadata {
        &self.metadata
    }

    fn set_cache_budget_bytes(&self, max_bytes: usize) {
        self.cluster_cache.set_max_bytes(max_bytes);
    }

    /// Cluster-sequential batch reader: scans directory entries `offset..offset+limit`,
    /// groups readable documents by `(cluster_num, blob_num)`, and decodes each compressed
    /// solid cluster once during indexing.
    fn read_searchable_batch(
        &self,
        offset: u32,
        limit: u32,
    ) -> Result<(Vec<NormalizedDocument>, u32), ArkError> {
        let capped = limit.min(200);
        let end = offset.saturating_add(capped).min(self.header.entry_count);
        let scanned = end.saturating_sub(offset);
        if scanned == 0 {
            return Ok((Vec::new(), 0));
        }

        let mut pending: Vec<(u32, u32, ZimDirEntry, String)> = Vec::new();
        for idx in offset..end {
            let Ok(entry) = self.read_entry_by_index(idx) else {
                continue;
            };
            if entry.namespace == b'M' {
                continue;
            }
            let ZimEntryPayload::Content {
                cluster_num,
                blob_num,
            } = entry.payload
            else {
                continue;
            };
            let mime = self.mime_for_id(entry.mime_id);
            let m_low = mime.to_ascii_lowercase();
            if !(m_low.starts_with("text/html")
                || m_low.starts_with("application/xhtml")
                || m_low.starts_with("text/markdown")
                || m_low.starts_with("text/plain"))
            {
                continue;
            }
            pending.push((cluster_num, blob_num, entry, mime));
        }

        // Decode entries grouped by solid cluster so each cluster decompresses exactly once.
        pending.sort_by_key(|(cluster_num, blob_num, _, _)| (*cluster_num, *blob_num));

        let mut docs = Vec::with_capacity(pending.len());
        for (cluster_num, blob_num, entry, mime_type) in pending {
            let Ok(bytes) = self.read_cluster_blob(cluster_num, blob_num) else {
                continue;
            };
            let canonical_path = Self::format_entry_path(entry.namespace, &entry.url);
            let raw_text = String::from_utf8_lossy(&bytes);
            let sanitized =
                sanitize_and_rewrite_html(&raw_text, &self.metadata.package_id, &canonical_path);
            let Ok(document_id) = derive_document_id(&self.metadata.package_id, &canonical_path)
            else {
                continue;
            };
            docs.push(NormalizedDocument {
                document_id,
                package_id: self.metadata.package_id.clone(),
                title: entry.title,
                entry_path: canonical_path.clone(),
                mime_type,
                safe_html: sanitized.safe_html,
                outline: sanitized.outline,
                links: sanitized.links,
                tags: Vec::new(),
                provenance: SourceProvenance {
                    package_id: self.metadata.package_id.clone(),
                    format: PackageFormat::Zim,
                    entry_path: canonical_path,
                    source_title: self.metadata.title.clone(),
                    license: self.metadata.license.clone(),
                    creator: self.metadata.creator.clone(),
                    language: self.metadata.language.clone(),
                },
            });
        }

        Ok((docs, scanned))
    }

    fn read_document(&self, entry_path: &str) -> Result<NormalizedDocument, ArkError> {
        let entry = self.lookup_flexible(entry_path)?;
        let ZimEntryPayload::Content {
            cluster_num,
            blob_num,
        } = entry.payload
        else {
            return Err(ArkError::EntryNotFound {
                package: self.metadata.package_id.to_string(),
                path: entry_path.to_owned(),
            });
        };

        let canonical_path = Self::format_entry_path(entry.namespace, &entry.url);
        let mime_type = self.mime_for_id(entry.mime_id);
        let bytes = self.read_cluster_blob(cluster_num, blob_num)?;
        let raw_text = String::from_utf8_lossy(&bytes);

        let sanitized =
            sanitize_and_rewrite_html(&raw_text, &self.metadata.package_id, &canonical_path);
        let document_id = derive_document_id(&self.metadata.package_id, &canonical_path)?;

        Ok(NormalizedDocument {
            document_id,
            package_id: self.metadata.package_id.clone(),
            title: entry.title,
            entry_path: canonical_path.clone(),
            mime_type,
            safe_html: sanitized.safe_html,
            outline: sanitized.outline,
            links: sanitized.links,
            tags: Vec::new(),
            provenance: SourceProvenance {
                package_id: self.metadata.package_id.clone(),
                format: PackageFormat::Zim,
                entry_path: canonical_path,
                source_title: self.metadata.title.clone(),
                license: self.metadata.license.clone(),
                creator: self.metadata.creator.clone(),
                language: self.metadata.language.clone(),
            },
        })
    }

    fn read_raw_asset(&self, asset_path: &str) -> Result<RawAsset, ArkError> {
        let entry = self.lookup_flexible(asset_path)?;
        let ZimEntryPayload::Content {
            cluster_num,
            blob_num,
        } = entry.payload
        else {
            return Err(ArkError::EntryNotFound {
                package: self.metadata.package_id.to_string(),
                path: asset_path.to_owned(),
            });
        };
        let canonical_path = Self::format_entry_path(entry.namespace, &entry.url);
        let mime_type = self.mime_for_id(entry.mime_id);
        let bytes = self.read_cluster_blob(cluster_num, blob_num)?;
        Ok(RawAsset {
            entry_path: canonical_path,
            mime_type,
            bytes,
        })
    }

    fn list_entries(&self, offset: u32, limit: u32) -> Result<Vec<EntrySummary>, ArkError> {
        let capped_limit = limit.min(200);
        let end = offset
            .saturating_add(capped_limit)
            .min(self.header.entry_count);
        let mut items = Vec::new();
        let mut idx = offset;
        while idx < end {
            let entry = self.read_entry_by_index(idx)?;
            idx += 1;
            if entry.namespace == b'M' || matches!(entry.payload, ZimEntryPayload::Special) {
                continue;
            }
            let is_redirect = matches!(entry.payload, ZimEntryPayload::Redirect { .. });
            let mime_type = if is_redirect {
                "application/x-zim-redirect".to_owned()
            } else {
                self.mime_for_id(entry.mime_id)
            };
            items.push(EntrySummary {
                entry_path: Self::format_entry_path(entry.namespace, &entry.url),
                title: entry.title,
                mime_type,
                is_redirect,
            });
        }
        Ok(items)
    }

    fn search_titles_fast(&self, query: &str, limit: usize) -> Result<Vec<EntrySummary>, ArkError> {
        let trimmed = query.trim();
        if trimmed.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let needle_lower = trimmed.to_lowercase();
        let raw_under = trimmed.replace(' ', "_");
        let lower_under = needle_lower.replace(' ', "_");
        let cap_under = {
            let mut chars = raw_under.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => raw_under.clone(),
            }
        };

        let mut base_probes = Vec::new();
        for p in [raw_under, cap_under, lower_under] {
            if !p.is_empty() && !base_probes.contains(&p) {
                base_probes.push(p);
            }
        }
        let mut all_probes = base_probes.clone();
        for p in &base_probes {
            let a_pref = format!("A/{p}");
            if !all_probes.contains(&a_pref) {
                all_probes.push(a_pref);
            }
        }

        let mut seen_paths = std::collections::HashSet::new();
        let mut collected = Vec::new();

        for ns in [b'C', b'A'] {
            for probe in &all_probes {
                let start_idx = self.lower_bound_ns_url(ns, probe)?;
                let scan_end = start_idx.saturating_add(40).min(self.header.entry_count);
                for idx in start_idx..scan_end {
                    let entry = self.read_entry_by_index(idx)?;
                    if entry.namespace != ns {
                        break;
                    }
                    let url_clean = entry.url.strip_prefix("A/").unwrap_or(&entry.url);
                    let url_fold = url_clean.replace('_', " ").to_lowercase();
                    let title_fold = entry.title.to_lowercase();
                    if !url_fold.starts_with(&needle_lower)
                        && !title_fold.starts_with(&needle_lower)
                    {
                        // Once binary-sorted URL passes our case-folded prefix window, stop early
                        if !entry.url.starts_with(probe) {
                            break;
                        }
                        continue;
                    }

                    let Ok(resolved) = self.resolve_redirects(entry, &url_fold) else {
                        continue;
                    };
                    if resolved.namespace == b'M'
                        || !matches!(resolved.payload, ZimEntryPayload::Content { .. })
                    {
                        continue;
                    }
                    let mime = self.mime_for_id(resolved.mime_id);
                    let m_low = mime.to_ascii_lowercase();
                    if !(m_low.starts_with("text/html")
                        || m_low.starts_with("application/xhtml")
                        || m_low.starts_with("text/plain"))
                    {
                        continue;
                    }
                    let canonical = Self::format_entry_path(resolved.namespace, &resolved.url);
                    if seen_paths.insert(canonical.clone()) {
                        collected.push(EntrySummary {
                            entry_path: canonical,
                            title: resolved.title,
                            mime_type: mime,
                            is_redirect: false,
                        });
                    }
                }
            }
        }

        collected.sort_by_key(|item| {
            let tf = item.title.to_lowercase();
            let rank = if tf == needle_lower {
                0u8
            } else if tf.starts_with(&needle_lower) {
                1
            } else {
                2
            };
            (rank, item.title.len())
        });
        collected.truncate(limit);
        Ok(collected)
    }
}

#[cfg(test)]
mod tests {
    use ark_vfs::MemoryArchiveSource;

    use super::*;

    /// Builds a valid synthetic ZIM v6 binary in memory with articles, an image asset,
    /// a redirect entry, and `M/` metadata to test full zero-copy parsing end-to-end.
    fn build_synthetic_zim_v6() -> Vec<u8> {
        let mut buf = vec![0u8; ZIM_HEADER_LEN];

        // MIME table at offset 80: 0="text/html", 1="image/png", 2="text/plain"
        let mime_list_pos = buf.len() as u64;
        for m in ["text/html", "image/png", "text/plain"] {
            buf.extend_from_slice(m.as_bytes());
            buf.push(0);
        }
        buf.push(0);

        // Cluster 0 (uncompressed, 32-bit offsets):
        // blob 0: Water article HTML, blob 1: PNG bytes, blob 2: Title, blob 3: License
        let blobs: &[&[u8]] = &[
            b"<h1>Water</h1><script>evil()</script><p>See <a href=\"H2O\">redirect</a></p><img src=\"img/drop.png\" />",
            &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A],
            b"Civilization Survival Encyclopedia",
            b"CC-BY-SA-4.0",
        ];
        let cluster_0_offset = buf.len() as u64;
        buf.push(0x01); // compression=1 (uncompressed), extended=0 (u32 offsets)
        let offset_table_bytes = (blobs.len() + 1) * 4;
        let mut running = offset_table_bytes as u32;
        for blob in blobs {
            buf.extend_from_slice(&running.to_le_bytes());
            running += blob.len() as u32;
        }
        buf.extend_from_slice(&running.to_le_bytes());
        for blob in blobs {
            buf.extend_from_slice(blob);
        }

        // Entries MUST be sorted by (namespace, url):
        // 0: ('C', "H2O") -> Redirect to index 1 ("Water")
        // 1: ('C', "Water") -> Content (cluster 0, blob 0, mime 0)
        // 2: ('C', "img/drop.png") -> Content (cluster 0, blob 1, mime 1)
        // 3: ('M', "License") -> Content (cluster 0, blob 3, mime 2)
        // 4: ('M', "Title") -> Content (cluster 0, blob 2, mime 2)
        let mut entry_offsets = Vec::new();

        // Entry 0: Redirect ('C', "H2O" -> target 1)
        entry_offsets.push(buf.len() as u64);
        buf.extend_from_slice(&REDIRECT_MIME_ID.to_le_bytes());
        buf.push(0);
        buf.push(b'C');
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(b"H2O\0H2O Redirect\0");

        let push_content =
            |buf: &mut Vec<u8>, mime: u16, ns: u8, blob: u32, url: &str, title: &str| -> u64 {
                let off = buf.len() as u64;
                buf.extend_from_slice(&mime.to_le_bytes());
                buf.push(0);
                buf.push(ns);
                buf.extend_from_slice(&0u32.to_le_bytes());
                buf.extend_from_slice(&0u32.to_le_bytes()); // cluster 0
                buf.extend_from_slice(&blob.to_le_bytes());
                buf.extend_from_slice(url.as_bytes());
                buf.push(0);
                buf.extend_from_slice(title.as_bytes());
                buf.push(0);
                off
            };

        entry_offsets.push(push_content(&mut buf, 0, b'C', 0, "Water", "Water"));
        entry_offsets.push(push_content(&mut buf, 1, b'C', 1, "img/drop.png", ""));
        entry_offsets.push(push_content(&mut buf, 2, b'M', 3, "License", ""));
        entry_offsets.push(push_content(&mut buf, 2, b'M', 2, "Title", ""));

        let url_ptr_pos = buf.len() as u64;
        for off in &entry_offsets {
            buf.extend_from_slice(&off.to_le_bytes());
        }

        let cluster_ptr_pos = buf.len() as u64;
        buf.extend_from_slice(&cluster_0_offset.to_le_bytes());

        let checksum_pos = buf.len() as u64;
        buf.extend_from_slice(&[0u8; 16]);

        // Fill 80-byte ZIM header
        buf[0..4].copy_from_slice(&ZIM_MAGIC.to_le_bytes());
        buf[4..6].copy_from_slice(&6u16.to_le_bytes());
        buf[6..8].copy_from_slice(&1u16.to_le_bytes());
        buf[24..28].copy_from_slice(&(entry_offsets.len() as u32).to_le_bytes());
        buf[28..32].copy_from_slice(&1u32.to_le_bytes());
        buf[32..40].copy_from_slice(&url_ptr_pos.to_le_bytes());
        buf[40..48].copy_from_slice(&url_ptr_pos.to_le_bytes());
        buf[48..56].copy_from_slice(&cluster_ptr_pos.to_le_bytes());
        buf[56..64].copy_from_slice(&mime_list_pos.to_le_bytes());
        buf[64..68].copy_from_slice(&1u32.to_le_bytes()); // mainPage = index 1 ("Water")
        buf[68..72].copy_from_slice(&u32::MAX.to_le_bytes());
        buf[72..80].copy_from_slice(&checksum_pos.to_le_bytes());

        buf
    }

    #[test]
    fn reads_zim_metadata_redirects_sanitized_articles_and_raw_assets() {
        let zim_bytes = build_synthetic_zim_v6();
        let pkg_id = PackageId::parse("kiwix.survival.en").expect("valid pkg id");
        let source = Arc::new(MemoryArchiveSource::new(zim_bytes));

        let reader = ZimPackageReader::open_source(pkg_id, source).expect("opens synthetic ZIM");
        assert_eq!(
            reader.metadata().title,
            "Civilization Survival Encyclopedia"
        );
        assert_eq!(reader.metadata().license.as_deref(), Some("CC-BY-SA-4.0"));
        assert_eq!(reader.metadata().main_entry_path.as_deref(), Some("Water"));

        // Follow redirect "H2O" -> "Water"
        let doc = reader.read_document("H2O").expect("resolves redirect");
        assert_eq!(doc.title, "Water");
        assert_eq!(doc.entry_path, "Water");
        assert!(!doc.safe_html.contains("<script"));
        assert!(
            doc.safe_html
                .contains("http://ark.localhost/pkg/kiwix.survival.en/asset/img/drop.png")
        );
        assert_eq!(doc.outline.len(), 1);
        assert_eq!(doc.outline[0].text, "Water");

        // Stream binary image asset directly
        let asset = reader
            .read_raw_asset("img/drop.png")
            .expect("reads raw PNG");
        assert_eq!(asset.mime_type, "image/png");
        assert_eq!(&asset.bytes[1..4], b"PNG");

        let entries = reader
            .list_entries(0, 10)
            .expect("lists non-metadata entries");
        assert_eq!(entries.len(), 3);

        // Zero-index O(log N) title search must resolve both direct lowercase "wat" and redirect "h2o" -> "Water"!
        let fast_direct = reader
            .search_titles_fast("wat", 5)
            .expect("fast b-tree prefix lookup");
        assert_eq!(fast_direct.len(), 1);
        assert_eq!(fast_direct[0].title, "Water");
        assert_eq!(fast_direct[0].entry_path, "Water");

        let fast_redirect = reader
            .search_titles_fast("h2o", 5)
            .expect("fast b-tree redirect lookup");
        assert_eq!(fast_redirect.len(), 1);
        assert_eq!(fast_redirect[0].entry_path, "Water");
    }

    /// Encodes a valid RFC 8878 single-segment raw-block Zstd frame (no compression crate needed).
    fn wrap_raw_zstd_frame(payload: &[u8]) -> Vec<u8> {
        assert!(payload.len() < 256, "single-byte FCS helper");
        let mut frame = Vec::with_capacity(payload.len() + 9);
        frame.extend_from_slice(&[0x28, 0xB5, 0x2F, 0xFD]); // Zstd magic
        frame.push(0x20); // Single_Segment=1, FCS_Field_Size=0 (1-byte content size)
        frame.push(payload.len() as u8);
        let bh = ((payload.len() as u32) << 3) | 1; // Last_Block=1, Block_Type=0 (Raw)
        frame.push((bh & 0xFF) as u8);
        frame.push(((bh >> 8) & 0xFF) as u8);
        frame.push(((bh >> 16) & 0xFF) as u8);
        frame.extend_from_slice(payload);
        frame
    }

    #[test]
    fn cluster_lru_cache_reuses_decoded_clusters_and_respects_budget_eviction() {
        let mut buf = vec![0u8; ZIM_HEADER_LEN];
        let mime_list_pos = buf.len() as u64;
        buf.extend_from_slice(b"text/html\0\0");

        let blobs: &[&[u8]] = &[
            b"<h1>Alpha</h1><p>First article</p>",
            b"<h1>Beta</h1><p>Second article</p>",
        ];
        let mut raw_cluster = Vec::new();
        let table_bytes = (blobs.len() + 1) * 4;
        let mut run = table_bytes as u32;
        for b in blobs {
            raw_cluster.extend_from_slice(&run.to_le_bytes());
            run += b.len() as u32;
        }
        raw_cluster.extend_from_slice(&run.to_le_bytes());
        for b in blobs {
            raw_cluster.extend_from_slice(b);
        }

        let zstd_frame = wrap_raw_zstd_frame(&raw_cluster);
        let cluster_0_offset = buf.len() as u64;
        buf.push(0x05); // compression=5 (Zstd), extended=0 (u32 offsets)
        buf.extend_from_slice(&zstd_frame);

        let mut entry_offsets = Vec::new();
        for (i, (url, title)) in [("Alpha", "Alpha"), ("Beta", "Beta")].iter().enumerate() {
            entry_offsets.push(buf.len() as u64);
            buf.extend_from_slice(&0u16.to_le_bytes()); // text/html
            buf.push(0);
            buf.push(b'C');
            buf.extend_from_slice(&0u32.to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes()); // cluster 0
            buf.extend_from_slice(&(i as u32).to_le_bytes());
            buf.extend_from_slice(url.as_bytes());
            buf.push(0);
            buf.extend_from_slice(title.as_bytes());
            buf.push(0);
        }

        let url_ptr_pos = buf.len() as u64;
        for off in &entry_offsets {
            buf.extend_from_slice(&off.to_le_bytes());
        }
        let cluster_ptr_pos = buf.len() as u64;
        buf.extend_from_slice(&cluster_0_offset.to_le_bytes());
        let checksum_pos = buf.len() as u64;
        buf.extend_from_slice(&[0u8; 16]);

        buf[0..4].copy_from_slice(&ZIM_MAGIC.to_le_bytes());
        buf[4..6].copy_from_slice(&6u16.to_le_bytes());
        buf[6..8].copy_from_slice(&1u16.to_le_bytes());
        buf[24..28].copy_from_slice(&(entry_offsets.len() as u32).to_le_bytes());
        buf[28..32].copy_from_slice(&1u32.to_le_bytes());
        buf[32..40].copy_from_slice(&url_ptr_pos.to_le_bytes());
        buf[40..48].copy_from_slice(&url_ptr_pos.to_le_bytes());
        buf[48..56].copy_from_slice(&cluster_ptr_pos.to_le_bytes());
        buf[56..64].copy_from_slice(&mime_list_pos.to_le_bytes());
        buf[64..68].copy_from_slice(&0u32.to_le_bytes());
        buf[68..72].copy_from_slice(&u32::MAX.to_le_bytes());
        buf[72..80].copy_from_slice(&checksum_pos.to_le_bytes());

        let pkg_id = PackageId::parse("zim.cache.test").expect("valid pkg id");
        let reader = ZimPackageReader::open_source(pkg_id, Arc::new(MemoryArchiveSource::new(buf)))
            .expect("open zstd ZIM");

        let (docs, scanned) = reader
            .read_searchable_batch(0, 10)
            .expect("batch read cluster");
        assert_eq!(scanned, 2);
        assert_eq!(docs.len(), 2);

        let (hits, misses, cached_bytes) = reader.cluster_cache_stats();
        assert_eq!(misses, 1, "solid cluster must decompress exactly once");
        assert!(hits >= 1, "second blob must hit LRU cluster cache");
        assert!(cached_bytes > 0);

        reader.set_cache_budget_bytes(0);
        let (_, _, evicted_bytes) = reader.cluster_cache_stats();
        assert_eq!(
            evicted_bytes, 0,
            "zero budget must evict all cached clusters"
        );
    }
}
