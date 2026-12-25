//! Zero-heap `#![no_std]` LZSS compressor and decompressor (4 KiB sliding window).
//!
//! Stream format:
//! Repeated groups of 1 control byte followed by up to 8 items (LSB first: bit 0..7):
//! - `bit == 0`: 1 literal byte.
//! - `bit == 1`: 2-byte match token `[b0, b1]`:
//!   - `distance = (((b0 as usize & 0xF0) << 4) | (b1 as usize)) + 1` (`1..=4096`)
//!   - `length   = (b0 as usize & 0x0F) + 3` (`3..=18`)

use crate::MicroError;

pub const LZSS_WINDOW_SIZE: usize = 4096;
pub const LZSS_MIN_MATCH: usize = 3;
pub const LZSS_MAX_MATCH: usize = 18;

/// Decompresses an LZSS byte slice directly into `dst` with zero heap allocations
/// and fewer than 32 bytes of stack state.
pub fn lzss_decompress(src: &[u8], dst: &mut [u8]) -> Result<usize, MicroError> {
    let mut sp = 0usize;
    let mut dp = 0usize;

    while sp < src.len() {
        let flags = src[sp];
        sp += 1;

        for bit in 0..8 {
            if sp >= src.len() {
                break;
            }
            if (flags & (1u8 << bit)) == 0 {
                if dp >= dst.len() {
                    return Err(MicroError::BufferTooSmall);
                }
                dst[dp] = src[sp];
                sp += 1;
                dp += 1;
            } else {
                if sp + 1 >= src.len() {
                    return Err(MicroError::CorruptPayload);
                }
                let b0 = usize::from(src[sp]);
                let b1 = usize::from(src[sp + 1]);
                sp += 2;

                let distance = ((b0 & 0xF0) << 4) | b1;
                let back = distance + 1;
                let length = (b0 & 0x0F) + LZSS_MIN_MATCH;

                if back > dp || dp.saturating_add(length) > dst.len() {
                    return Err(if back > dp {
                        MicroError::CorruptPayload
                    } else {
                        MicroError::BufferTooSmall
                    });
                }

                let copy_start = dp - back;
                for i in 0..length {
                    dst[dp + i] = dst[copy_start + i];
                }
                dp += length;
            }
        }
    }

    Ok(dp)
}

/// Compresses `src` into `dst` using a 4 KiB sliding window with zero heap allocations.
/// Returns `Ok(compressed_len)` or `Err(MicroError::BufferTooSmall)` if `dst` cannot hold output.
pub fn lzss_compress(src: &[u8], dst: &mut [u8]) -> Result<usize, MicroError> {
    let mut sp = 0usize;
    let mut dp = 0usize;

    while sp < src.len() {
        if dp >= dst.len() {
            return Err(MicroError::BufferTooSmall);
        }
        let flag_pos = dp;
        dst[flag_pos] = 0;
        dp += 1;

        let mut flags = 0u8;
        for bit in 0..8 {
            if sp >= src.len() {
                break;
            }

            let window_start = sp.saturating_sub(LZSS_WINDOW_SIZE);
            let max_len = (src.len() - sp).min(LZSS_MAX_MATCH);

            let mut best_len = 0usize;
            let mut best_dist = 0usize;

            if max_len >= LZSS_MIN_MATCH {
                let first = src[sp];
                let second = src[sp + 1];
                let mut cand = sp;
                while cand > window_start {
                    cand -= 1;
                    if src[cand] == first && src[cand + 1] == second {
                        let mut mlen = 2usize;
                        while mlen < max_len && src[cand + mlen] == src[sp + mlen] {
                            mlen += 1;
                        }
                        if mlen > best_len {
                            best_len = mlen;
                            best_dist = sp - cand;
                            if best_len == LZSS_MAX_MATCH {
                                break;
                            }
                        }
                    }
                }
            }

            if best_len >= LZSS_MIN_MATCH {
                if dp + 1 >= dst.len() {
                    return Err(MicroError::BufferTooSmall);
                }
                flags |= 1u8 << bit;
                let dist_code = best_dist - 1;
                let len_code = best_len - LZSS_MIN_MATCH;
                dst[dp] = (((dist_code >> 4) & 0xF0) | (len_code & 0x0F)) as u8;
                dst[dp + 1] = (dist_code & 0xFF) as u8;
                dp += 2;
                sp += best_len;
            } else {
                if dp >= dst.len() {
                    return Err(MicroError::BufferTooSmall);
                }
                dst[dp] = src[sp];
                dp += 1;
                sp += 1;
            }
        }
        dst[flag_pos] = flags;
    }

    Ok(dp)
}
