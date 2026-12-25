use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use ark_formats::PackageReader;
use ark_micro::{
    HEADER_SIZE, INDEX_RECORD_SIZE, MICRO_FLAG_CATALOG, MICRO_FLAG_LZSS, MicroBlockDevice,
    MicroError, MicroHeader, MicroIndexRecord, MicroVaultReader, crc32_compute, hash_lookup_key,
    lzss_compress, paginate_for_screen, render_portal_html_into,
};
use ark_types::{ArkError, BudgetMeter};
use ark_vfs::{ArchiveSource, FileArchiveSource};
use serde::{Deserialize, Serialize};

/// Default per-article uncompressed ceiling (16 KiB) so ESP32 nodes need < 48 KiB total SRAM.
pub const DEFAULT_MAX_MICRO_ENTRY_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicroEntryInput {
    pub slug: String,
    pub title: String,
    pub html_or_text_body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicroCompileConfig {
    pub sd_budget_bytes: u64,
    pub max_entry_uncompressed_bytes: usize,
    pub max_entries: usize,
}

impl Default for MicroCompileConfig {
    fn default() -> Self {
        Self {
            sd_budget_bytes: 64 * 1024 * 1024, // 64 MiB default microSD / SPIFFS slice
            max_entry_uncompressed_bytes: DEFAULT_MAX_MICRO_ENTRY_BYTES,
            max_entries: 10_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicroCompileReport {
    pub output_path: PathBuf,
    pub entry_count: u32,
    pub index_record_count: u32,
    pub uncompressed_payload_bytes: u64,
    pub final_file_bytes: u64,
    pub compression_ratio_permille: u16,
    pub crc32_hex: String,
    pub truncated_entries: usize,
    pub skipped_over_budget: usize,
    pub budget_meter: BudgetMeter,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicroScreenPreview {
    pub slug: String,
    pub title: String,
    pub page_index: usize,
    pub total_pages: usize,
    pub cols: usize,
    pub rows: usize,
    pub page_text: String,
}

/// Positional `MicroBlockDevice` adapter backed by `ark-vfs::FileArchiveSource` (zero full-file RAM load).
#[derive(Debug)]
pub struct FileMicroBlockDevice {
    source: FileArchiveSource,
}

impl FileMicroBlockDevice {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ArkError> {
        Ok(Self {
            source: FileArchiveSource::open(path)?,
        })
    }
}

impl MicroBlockDevice for FileMicroBlockDevice {
    fn size_bytes(&self) -> u64 {
        self.source.size_bytes()
    }

    fn read_exact_at(&self, offset: u64, dst: &mut [u8]) -> Result<(), MicroError> {
        let bytes = self
            .source
            .read_at(offset, dst.len())
            .map_err(|_| MicroError::BufferTooSmall)?;
        if bytes.len() != dst.len() {
            return Err(MicroError::BufferTooSmall);
        }
        dst.copy_from_slice(&bytes);
        Ok(())
    }
}

/// Converts sanitized HTML or Markdown into compact plain/micro-Markdown text optimized for ESP32 portals & e-ink screens.
pub fn html_to_clean_micro_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    let mut skip_block_until: Option<&'static str> = None;

    while i < bytes.len() {
        if let Some(end_tag) = skip_block_until {
            if input[i..].to_ascii_lowercase().starts_with(end_tag) {
                i += end_tag.len();
                skip_block_until = None;
            } else {
                let ch_len = input[i..].chars().next().map_or(1, char::len_utf8);
                i += ch_len;
            }
            continue;
        }

        if bytes[i] == b'<'
            && let Some(rel_close) = input[i..].find('>')
        {
            let tag_raw = &input[i + 1..i + rel_close];
            let tag_lower = tag_raw
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_matches('/')
                .to_ascii_lowercase();
            let is_closing = tag_raw.trim_start().starts_with('/');

            if !is_closing && tag_lower == "script" {
                skip_block_until = Some("</script>");
            } else if !is_closing && tag_lower == "style" {
                skip_block_until = Some("</style>");
            } else if !is_closing && matches!(tag_lower.as_str(), "h1" | "h2" | "h3") {
                if !out.ends_with('\n') && !out.is_empty() {
                    out.push('\n');
                }
                out.push_str("# ");
            } else if !is_closing && tag_lower == "li" {
                if !out.ends_with('\n') && !out.is_empty() {
                    out.push('\n');
                }
                out.push_str("- ");
            } else if matches!(
                tag_lower.as_str(),
                "p" | "br" | "div" | "tr" | "h1" | "h2" | "h3" | "h4" | "li" | "blockquote"
            ) && !out.ends_with('\n')
                && !out.is_empty()
            {
                out.push('\n');
            } else if matches!(tag_lower.as_str(), "td" | "th") && !is_closing {
                out.push(' ');
            }
            i += rel_close + 1;
            continue;
        }

        if bytes[i] == b'&'
            && let Some(semi) = input[i..].find(';')
            && semi <= 10
        {
            let entity = &input[i + 1..i + semi];
            let decoded = match entity {
                "nbsp" => Some(" "),
                "amp" => Some("&"),
                "lt" => Some("<"),
                "gt" => Some(">"),
                "quot" => Some("\""),
                "#39" | "apos" => Some("'"),
                "mdash" => Some("—"),
                "ndash" => Some("–"),
                "bull" | "middot" => Some("·"),
                _ => None,
            };
            if let Some(rep) = decoded {
                out.push_str(rep);
                i += semi + 1;
                continue;
            }
        }

        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    // Normalize whitespace lines cleanly
    let mut cleaned_lines = Vec::new();
    let mut prev_empty = true;
    for raw_line in out.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            if !prev_empty {
                cleaned_lines.push("");
                prev_empty = true;
            }
        } else {
            cleaned_lines.push(trimmed);
            prev_empty = false;
        }
    }
    cleaned_lines.join("\n").trim().to_owned()
}

fn truncate_utf8_boundary(s: &str, max_bytes: usize) -> (&str, bool) {
    if s.len() <= max_bytes {
        return (s, false);
    }
    let mut cut = max_bytes;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    (&s[..cut], true)
}

fn normalize_micro_slug(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            out.push(ch.to_ascii_lowercase());
        } else if (ch == '/' || ch == ' ') && !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= 96 {
            break;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "entry".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Compiles normalized entries into an `.arkmicro` v1 container enforcing `config.sd_budget_bytes`.
pub fn compile_entries_to_arkmicro(
    entries: &[MicroEntryInput],
    config: &MicroCompileConfig,
    output_path: impl AsRef<Path>,
) -> Result<MicroCompileReport, ArkError> {
    if config.sd_budget_bytes < HEADER_SIZE as u64 {
        return Err(ArkError::BudgetExceeded {
            dimension: "esp32_sd_budget",
            required: HEADER_SIZE as u64,
            limit: config.sd_budget_bytes,
        });
    }

    let entry_cap = config.max_entry_uncompressed_bytes.clamp(512, 32 * 1024);

    let mut index_records: Vec<MicroIndexRecord> = Vec::new();
    let mut seen_hashes: HashSet<u64> = HashSet::new();
    let mut catalog_buf: Vec<u8> = Vec::new();
    let mut payload_buf: Vec<u8> = Vec::new();

    let mut admitted_articles = 0u32;
    let mut truncated_entries = 0usize;
    let mut skipped_over_budget = 0usize;
    let mut uncompressed_payload_bytes = 0u64;

    for (idx, item) in entries.iter().enumerate() {
        if (admitted_articles as usize) >= config.max_entries {
            break;
        }

        let base_slug = normalize_micro_slug(&item.slug);
        let slug = if seen_hashes.contains(&hash_lookup_key(&base_slug)) {
            format!("{base_slug}-{idx}")
        } else {
            base_slug
        };
        let (slug_slice, _) = truncate_utf8_boundary(&slug, 120);
        let clean_title = item.title.trim();
        let fallback_title = if clean_title.is_empty() {
            slug_slice
        } else {
            clean_title
        };
        let (title_slice, _) = truncate_utf8_boundary(fallback_title, 180);

        let slug_hash = hash_lookup_key(slug_slice);
        if seen_hashes.contains(&slug_hash) {
            continue;
        }

        let clean_body = html_to_clean_micro_text(&item.html_or_text_body);
        let header_overhead = 3 + slug_slice.len() + title_slice.len();
        let body_limit = entry_cap.saturating_sub(header_overhead + 8);
        let (body_slice, was_truncated) = truncate_utf8_boundary(&clean_body, body_limit);

        let mut frame = Vec::with_capacity(header_overhead + body_slice.len() + 6);
        frame.push(slug_slice.len() as u8);
        let title_bytes = title_slice.as_bytes();
        frame.extend_from_slice(&(title_bytes.len() as u16).to_le_bytes());
        frame.extend_from_slice(slug_slice.as_bytes());
        frame.extend_from_slice(title_bytes);
        frame.extend_from_slice(body_slice.as_bytes());
        if was_truncated {
            frame.extend_from_slice(b"\n[...]");
        }

        let uncomp_len = frame.len();
        let mut comp_scratch = vec![0u8; uncomp_len + (uncomp_len / 7) + 32];
        let stored_slice: &[u8] = match lzss_compress(&frame, &mut comp_scratch) {
            Ok(clen) if clen < uncomp_len => &comp_scratch[..clen],
            _ => &frame,
        };

        let title_hash = hash_lookup_key(title_slice);
        let add_title_alias = title_hash != slug_hash && !seen_hashes.contains(&title_hash);
        let new_index_count = if add_title_alias { 2usize } else { 1usize };
        let cat_entry_len = 10 + slug_slice.len() + title_slice.len();

        let projected_total = (HEADER_SIZE
            + (index_records.len() + new_index_count) * INDEX_RECORD_SIZE
            + catalog_buf.len()
            + cat_entry_len
            + payload_buf.len()
            + stored_slice.len()) as u64;

        if projected_total > config.sd_budget_bytes {
            skipped_over_budget += 1;
            continue;
        }

        if was_truncated {
            truncated_entries += 1;
        }

        let rel_offset = payload_buf.len() as u64;
        payload_buf.extend_from_slice(stored_slice);
        uncompressed_payload_bytes = uncompressed_payload_bytes.saturating_add(uncomp_len as u64);

        seen_hashes.insert(slug_hash);
        index_records.push(MicroIndexRecord {
            key_hash64: slug_hash,
            payload_rel_offset: rel_offset,
            compressed_len: stored_slice.len() as u32,
            uncompressed_len: uncomp_len as u32,
        });

        if add_title_alias {
            seen_hashes.insert(title_hash);
            index_records.push(MicroIndexRecord {
                key_hash64: title_hash,
                payload_rel_offset: rel_offset,
                compressed_len: stored_slice.len() as u32,
                uncompressed_len: uncomp_len as u32,
            });
        }

        catalog_buf.extend_from_slice(&slug_hash.to_le_bytes());
        catalog_buf.push(slug_slice.len() as u8);
        catalog_buf.push(title_slice.len() as u8);
        catalog_buf.extend_from_slice(slug_slice.as_bytes());
        catalog_buf.extend_from_slice(title_slice.as_bytes());

        admitted_articles += 1;
    }

    // Sort all index records strictly ascending by key_hash64 for O(log N) binary search on ESP32
    index_records.sort_by_key(|r| r.key_hash64);

    let index_offset = HEADER_SIZE as u64;
    let index_table_bytes_len = index_records.len() * INDEX_RECORD_SIZE;
    let payload_offset = index_offset + (index_table_bytes_len as u64) + (catalog_buf.len() as u64);

    let mut body_after_header =
        Vec::with_capacity(index_table_bytes_len + catalog_buf.len() + payload_buf.len());
    for rec in &index_records {
        body_after_header.extend_from_slice(&rec.encode());
    }
    body_after_header.extend_from_slice(&catalog_buf);
    body_after_header.extend_from_slice(&payload_buf);

    let content_crc32 = crc32_compute(&body_after_header);
    let header = MicroHeader::new(
        MICRO_FLAG_LZSS | MICRO_FLAG_CATALOG,
        index_records.len() as u32,
        index_offset,
        payload_offset,
        content_crc32,
    );

    let out_path = output_path.as_ref().to_path_buf();
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = out_path.with_extension("arkmicro.tmp");
    let mut final_bytes = Vec::with_capacity(HEADER_SIZE + body_after_header.len());
    final_bytes.extend_from_slice(&header.encode());
    final_bytes.extend_from_slice(&body_after_header);
    fs::write(&tmp_path, &final_bytes)?;
    fs::rename(&tmp_path, &out_path)?;

    let final_file_bytes = final_bytes.len() as u64;
    let compression_ratio_permille = if uncompressed_payload_bytes == 0 {
        1000
    } else {
        let ratio =
            (u128::from(payload_buf.len() as u64) * 1000) / u128::from(uncompressed_payload_bytes);
        u16::try_from(ratio.min(9999)).unwrap_or(1000)
    };

    Ok(MicroCompileReport {
        output_path: out_path,
        entry_count: admitted_articles,
        index_record_count: index_records.len() as u32,
        uncompressed_payload_bytes,
        final_file_bytes,
        compression_ratio_permille,
        crc32_hex: format!("{content_crc32:08x}"),
        truncated_entries,
        skipped_over_budget,
        budget_meter: BudgetMeter::compute(final_file_bytes, config.sd_budget_bytes),
    })
}

/// Harvests articles from mounted `PackageReader`s (`.zim`, `.epub`, `.pdf`, Markdown, Personal Vault)
/// and compiles them into a single ESP32 `.arkmicro` container within `config.sd_budget_bytes`.
pub fn compile_readers_to_arkmicro(
    readers: &[&dyn PackageReader],
    config: &MicroCompileConfig,
    output_path: impl AsRef<Path>,
) -> Result<MicroCompileReport, ArkError> {
    let mut collected = Vec::new();
    for reader in readers {
        let entries = reader.list_entries(0, config.max_entries as u32)?;
        for item in entries {
            if collected.len() >= config.max_entries {
                break;
            }
            if item.is_redirect {
                continue;
            }
            if let Ok(doc) = reader.read_document(&item.entry_path) {
                collected.push(MicroEntryInput {
                    slug: doc.entry_path,
                    title: doc.title,
                    html_or_text_body: doc.safe_html,
                });
            }
        }
    }
    compile_entries_to_arkmicro(&collected, config, output_path)
}

/// Simulates the `#![no_std]` ESP32 Wi-Fi Captive Portal (`/` or `/?q=...` or `/a/<slug>`)
/// directly over an `.arkmicro` file using fixed 32 KiB SRAM buffers.
pub fn preview_esp32_wifi_portal(
    arkmicro_path: impl AsRef<Path>,
    request_path_and_query: &str,
) -> Result<(u16, String), ArkError> {
    let dev = FileMicroBlockDevice::open(arkmicro_path)?;
    let vault = MicroVaultReader::open(dev).map_err(|e| ArkError::CorruptArchive {
        format: "arkmicro",
        reason: format!("{e:?}"),
    })?;
    let mut scratch_comp = vec![0u8; 32 * 1024];
    let mut scratch_art = vec![0u8; 32 * 1024];
    let mut out_html = vec![0u8; 64 * 1024];

    let (status, len) = render_portal_html_into(
        &vault,
        request_path_and_query,
        &mut scratch_comp,
        &mut scratch_art,
        &mut out_html,
    )
    .map_err(|e| ArkError::CorruptArchive {
        format: "arkmicro",
        reason: format!("portal render error: {e:?}"),
    })?;

    let html =
        String::from_utf8(out_html[..len].to_vec()).map_err(|e| ArkError::CorruptArchive {
            format: "arkmicro",
            reason: e.to_string(),
        })?;
    Ok((status, html))
}

/// Simulates the `#![no_std]` ESP32 E-Ink / TFT display paginator (`cols × rows`) on an `.arkmicro` entry.
pub fn preview_esp32_eink_screen(
    arkmicro_path: impl AsRef<Path>,
    key: &str,
    cols: usize,
    rows: usize,
    page_index: usize,
) -> Result<MicroScreenPreview, ArkError> {
    let dev = FileMicroBlockDevice::open(&arkmicro_path)?;
    let vault = MicroVaultReader::open(dev).map_err(|e| ArkError::CorruptArchive {
        format: "arkmicro",
        reason: format!("{e:?}"),
    })?;

    let ok_crc = vault
        .verify_integrity()
        .map_err(|e| ArkError::CorruptArchive {
            format: "arkmicro",
            reason: format!("CRC check failed: {e:?}"),
        })?;
    if !ok_crc {
        return Err(ArkError::CorruptArchive {
            format: "arkmicro",
            reason: "CRC-32 integrity mismatch".into(),
        });
    }

    let mut scratch_comp = vec![0u8; 32 * 1024];
    let mut scratch_art = vec![0u8; 32 * 1024];
    let art = vault
        .lookup_by_key(key, &mut scratch_comp, &mut scratch_art)
        .map_err(|e| ArkError::CorruptArchive {
            format: "arkmicro",
            reason: format!("{e:?}"),
        })?
        .ok_or_else(|| ArkError::EntryNotFound {
            package: arkmicro_path.as_ref().display().to_string(),
            path: key.to_owned(),
        })?;

    let page = paginate_for_screen(art.body, cols, rows, page_index);
    Ok(MicroScreenPreview {
        slug: art.slug.to_owned(),
        title: art.title.to_owned(),
        page_index: page.page_index,
        total_pages: page.total_pages,
        cols,
        rows,
        page_text: art.body[page.byte_start..page.byte_end].to_owned(),
    })
}
