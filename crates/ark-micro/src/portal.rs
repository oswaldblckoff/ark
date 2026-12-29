//! Dual-mode `#![no_std]` ESP32 presentation engine:
//! 1. **Pocket Wi-Fi Ark Hotspot**: zero-heap HTTP/HTML renderer into a fixed `&mut [u8]` slice.
//! 2. **Standalone E-Ink / TFT Micro-Reader**: UTF-8 character word-wrap paginator for small SPI displays.

use core::str;

use crate::MicroError;
use crate::container::{MicroBlockDevice, MicroVaultReader};

/// Zero-heap byte buffer cursor formatting HTTP/HTML directly into static SRAM on ESP32.
struct BufWriter<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl<'a> BufWriter<'a> {
    const fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn write_bytes(&mut self, data: &[u8]) -> Result<(), MicroError> {
        let end = self
            .pos
            .checked_add(data.len())
            .ok_or(MicroError::BufferTooSmall)?;
        if end > self.buf.len() {
            return Err(MicroError::BufferTooSmall);
        }
        self.buf[self.pos..end].copy_from_slice(data);
        self.pos = end;
        Ok(())
    }

    fn write_str(&mut self, s: &str) -> Result<(), MicroError> {
        self.write_bytes(s.as_bytes())
    }

    fn write_u32(&mut self, mut n: u32) -> Result<(), MicroError> {
        if n == 0 {
            return self.write_bytes(b"0");
        }
        let mut digits = [0u8; 10];
        let mut i = 10usize;
        while n > 0 {
            i -= 1;
            digits[i] = b'0' + (n % 10) as u8;
            n /= 10;
        }
        self.write_bytes(&digits[i..])
    }

    fn write_html_escaped(&mut self, s: &str) -> Result<(), MicroError> {
        for &b in s.as_bytes() {
            match b {
                b'&' => self.write_bytes(b"&amp;")?,
                b'<' => self.write_bytes(b"&lt;")?,
                b'>' => self.write_bytes(b"&gt;")?,
                b'"' => self.write_bytes(b"&quot;")?,
                b'\'' => self.write_bytes(b"&#39;")?,
                _ => self.write_bytes(&[b])?,
            }
        }
        Ok(())
    }
}

fn percent_decode_into<'a>(raw: &str, out: &'a mut [u8]) -> &'a str {
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    let mut wp = 0usize;
    while i < bytes.len() && wp < out.len() {
        if bytes[i] == b'+' {
            out[wp] = b' ';
            wp += 1;
            i += 1;
        } else if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out[wp] = (hi << 4) | lo;
            wp += 1;
            i += 3;
        } else {
            out[wp] = bytes[i];
            wp += 1;
            i += 1;
        }
    }
    str::from_utf8(&out[..wp]).unwrap_or("")
}

const fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Renders an HTML5 page for the ESP32 Pocket Wi-Fi Captive Portal (`/` search directory or `/a/<slug>` article)
/// directly into `out_html` with zero heap allocations.
pub fn render_portal_html_into<D: MicroBlockDevice>(
    vault: &MicroVaultReader<D>,
    request_path_and_query: &str,
    scratch_compressed: &mut [u8],
    scratch_article: &mut [u8],
    out_html: &mut [u8],
) -> Result<(u16, usize), MicroError> {
    let mut w = BufWriter::new(out_html);

    let (path, query_part) = match request_path_and_query.find('?') {
        Some(idx) => (
            &request_path_and_query[..idx],
            &request_path_and_query[idx + 1..],
        ),
        None => (request_path_and_query, ""),
    };

    w.write_str(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>ARK Micro Portal</title>\
         <style>\
         body{margin:0;padding:18px 14px;background:#EFEBD8;color:#2A2428;font:15px/1.55 system-ui,sans-serif}\
         main{max-width:680px;margin:0 auto}\
         header{display:flex;justify-content:space-between;align-items:center;border-bottom:1px solid #D8D1B8;padding-bottom:10px;margin-bottom:14px}\
         a{color:#2A2428;font-weight:600}\
         form{display:flex;gap:8px;margin-bottom:14px}\
         input{flex:1;padding:8px 10px;border:1px solid #BFB697;border-radius:8px;background:#FAF8F0;color:#2A2428}\
         button{padding:8px 14px;border:0;border-radius:8px;background:#2A2428;color:#EFEBD8;font-weight:600}\
         .card{background:#FAF8F0;border:1px solid #D8D1B8;border-radius:12px;padding:14px 16px;margin-bottom:10px}\
         h1{font-size:21px;margin:0 0 8px}h2{font-size:17px;margin:14px 0 6px}p{margin:8px 0}\
         </style></head><body><main>\
         <header><a href=\"/\" style=\"text-decoration:none;font-size:17px\">ARK &middot; Pocket Wi-Fi Vault</a>\
         <small>",
    )?;
    w.write_u32(vault.header().entry_count)?;
    w.write_str(" articles</small></header>")?;

    if let Some(raw_key) = path.strip_prefix("/a/") {
        let mut key_buf = [0u8; 192];
        let decoded_key = percent_decode_into(raw_key, &mut key_buf);
        match vault.lookup_by_key(decoded_key, scratch_compressed, scratch_article)? {
            Some(art) => {
                w.write_str("<article class=\"card\"><h1>")?;
                w.write_html_escaped(art.title)?;
                w.write_str("</h1>")?;
                write_formatted_micro_body(&mut w, art.body)?;
                w.write_str("</article><p><a href=\"/\">&larr; Back to Directory</a></p></main></body></html>")?;
                return Ok((200, w.pos));
            }
            None => {
                w.write_str(
                    "<div class=\"card\"><h1>Article Not Found</h1><p>No entry matched <b>",
                )?;
                w.write_html_escaped(decoded_key)?;
                w.write_str(
                    "</b>.</p><p><a href=\"/\">Return to search</a></p></div></main></body></html>",
                )?;
                return Ok((404, w.pos));
            }
        }
    }

    let mut q_raw = "";
    for pair in query_part.split('&') {
        if let Some(val) = pair.strip_prefix("q=") {
            q_raw = val;
            break;
        }
    }
    let mut q_buf = [0u8; 128];
    let q_decoded = percent_decode_into(q_raw, &mut q_buf);

    w.write_str("<form action=\"/\" method=\"get\"><input name=\"q\" type=\"search\" placeholder=\"Search offline articles...\" value=\"")?;
    w.write_html_escaped(q_decoded)?;
    w.write_str("\"><button type=\"submit\">Search</button></form><div class=\"card\">")?;

    let mut hit_err: Option<MicroError> = None;
    let count = vault.search_catalog(q_decoded, 40, |hit| {
        if hit_err.is_some() {
            return;
        }
        let step = (|| -> Result<(), MicroError> {
            w.write_str("<p><a href=\"/a/")?;
            w.write_html_escaped(hit.slug)?;
            w.write_str("\">")?;
            w.write_html_escaped(hit.title)?;
            w.write_str("</a></p>")
        })();
        if let Err(e) = step {
            hit_err = Some(e);
        }
    })?;
    if let Some(e) = hit_err {
        return Err(e);
    }
    if count == 0 {
        w.write_str("<p>No matching articles found in this micro-vault.</p>")?;
    }
    w.write_str("</div></main></body></html>")?;
    Ok((200, w.pos))
}

fn write_formatted_micro_body(w: &mut BufWriter<'_>, body: &str) -> Result<(), MicroError> {
    for raw_line in body.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(h) = line.strip_prefix("# ") {
            w.write_str("<h2>")?;
            write_line_with_wikilinks(w, h)?;
            w.write_str("</h2>")?;
        } else if let Some(h) = line.strip_prefix("## ") {
            w.write_str("<h2>")?;
            write_line_with_wikilinks(w, h)?;
            w.write_str("</h2>")?;
        } else if let Some(li) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            w.write_str("<p>&bull; ")?;
            write_line_with_wikilinks(w, li)?;
            w.write_str("</p>")?;
        } else {
            w.write_str("<p>")?;
            write_line_with_wikilinks(w, line)?;
            w.write_str("</p>")?;
        }
    }
    Ok(())
}

fn write_line_with_wikilinks(w: &mut BufWriter<'_>, mut line: &str) -> Result<(), MicroError> {
    while let Some(open) = line.find("[[") {
        w.write_html_escaped(&line[..open])?;
        let rest = &line[open + 2..];
        if let Some(close) = rest.find("]]") {
            let inner = &rest[..close];
            let (target, label) = match inner.find('|') {
                Some(p) => (&inner[..p], &inner[p + 1..]),
                None => (inner, inner),
            };
            w.write_str("<a href=\"/a/")?;
            w.write_html_escaped(target.trim())?;
            w.write_str("\">")?;
            w.write_html_escaped(label.trim())?;
            w.write_str("</a>")?;
            line = &rest[close + 2..];
        } else {
            w.write_html_escaped(&line[open..])?;
            return Ok(());
        }
    }
    w.write_html_escaped(line)
}

/// Zero-copy slice bounds for a single e-ink / TFT display page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MicroDisplayPage {
    pub page_index: usize,
    pub total_pages: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub line_count: usize,
}

/// Paginates UTF-8 text (Latin + Cyrillic) for a fixed character grid (`cols × rows`, e.g. `36×12` e-ink)
/// with zero heap allocation, returning exact byte offsets for `requested_page`.
pub fn paginate_for_screen(
    text: &str,
    cols: usize,
    rows: usize,
    requested_page: usize,
) -> MicroDisplayPage {
    let safe_cols = cols.max(8);
    let safe_rows = rows.max(2);

    if text.is_empty() {
        return MicroDisplayPage {
            page_index: 0,
            total_pages: 1,
            byte_start: 0,
            byte_end: 0,
            line_count: 0,
        };
    }

    let mut cur_page = 0usize;
    let mut cur_lines = 0usize;
    let mut page_byte_start = 0usize;

    let mut matched_start = 0usize;
    let mut matched_end = text.len();
    let mut matched_lines = 0usize;
    let mut found_requested = false;

    let mut idx = 0usize;
    while idx < text.len() {
        if cur_lines == 0 {
            page_byte_start = idx;
        }

        // Advance up to `safe_cols` Unicode scalar values or next '\n', breaking cleanly on whitespace
        let mut line_end = idx;
        let mut last_space_after: Option<usize> = None;

        for (chars_seen, (rel_off, ch)) in text[idx..].char_indices().enumerate() {
            let abs_off = idx + rel_off;
            if ch == '\n' {
                line_end = abs_off + 1;
                break;
            }
            if chars_seen >= safe_cols {
                line_end = last_space_after.unwrap_or(abs_off);
                break;
            }
            let after_ch = abs_off + ch.len_utf8();
            if ch == ' ' || ch == '\t' {
                last_space_after = Some(after_ch);
            }
            line_end = after_ch;
        }

        if line_end <= idx {
            // Safety progress guarantee
            if let Some(ch) = text[idx..].chars().next() {
                line_end = idx + ch.len_utf8();
            } else {
                break;
            }
        }
        idx = line_end;
        cur_lines += 1;

        if cur_lines == safe_rows || idx >= text.len() {
            if cur_page == requested_page {
                matched_start = page_byte_start;
                matched_end = idx;
                matched_lines = cur_lines;
                found_requested = true;
            } else if !found_requested {
                // Keep tracking last page in case requested_page >= total_pages
                matched_start = page_byte_start;
                matched_end = idx;
                matched_lines = cur_lines;
            }
            if idx < text.len() {
                cur_page += 1;
                cur_lines = 0;
            }
        }
    }

    let total_pages = cur_page + 1;
    let clamped_page = requested_page.min(total_pages - 1);

    MicroDisplayPage {
        page_index: clamped_page,
        total_pages,
        byte_start: matched_start,
        byte_end: matched_end,
        line_count: matched_lines,
    }
}
