use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use ark_types::ArkError;
use serde::{Deserialize, Serialize};

const MAX_SCAN_DEPTH: usize = 6;
const MAX_SCAN_TRACKS: usize = 5_000;
const MAX_TAG_READ_BYTES: u64 = 128 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioTrackHandle {
    pub file_path: PathBuf,
    pub mime_type: &'static str,
    pub cover_path: Option<PathBuf>,
    pub cover_mime: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioFolderInfo {
    pub path: String,
    pub label: String,
    pub is_internal: bool,
    pub track_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioTrackInfo {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub folder_path: String,
    pub folder_label: String,
    pub is_internal: bool,
    pub ext: String,
    pub size_bytes: u64,
    pub has_cover: bool,
    pub stream_url: String,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioLibrarySnapshot {
    pub internal_media_dir: String,
    pub folders: Vec<AudioFolderInfo>,
    pub tracks: Vec<AudioTrackInfo>,
}

#[derive(Debug, Default)]
struct ParsedAudioTags {
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
}

/// Maps a lowercase file extension (without leading dot) to its standard audio MIME type.
pub fn audio_mime_for_ext(ext: &str) -> Option<&'static str> {
    match ext {
        "flac" => Some("audio/flac"),
        "mp3" => Some("audio/mpeg"),
        "ogg" | "oga" => Some("audio/ogg"),
        "opus" => Some("audio/opus"),
        "wav" => Some("audio/wav"),
        "m4a" | "mp4" => Some("audio/mp4"),
        "aac" => Some("audio/aac"),
        "webm" => Some("audio/webm"),
        _ => None,
    }
}

/// Parses an HTTP `Range: bytes=...` header into an inclusive `(start, end)` byte range
/// capped to `max_chunk_bytes` so large lossless audio files stream with constant RAM.
pub fn parse_byte_range(header: &str, total_len: u64, max_chunk_bytes: u64) -> Option<(u64, u64)> {
    if total_len == 0 || max_chunk_bytes == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (start_s, end_s) = first.split_once('-')?;

    if start_s.is_empty() {
        let suffix = end_s.parse::<u64>().ok()?.min(total_len);
        if suffix == 0 {
            return None;
        }
        return Some((total_len - suffix, total_len - 1));
    }

    let start = start_s.parse::<u64>().ok()?;
    if start >= total_len {
        return None;
    }
    let cap_end = start.saturating_add(max_chunk_bytes).saturating_sub(1);
    let end = if end_s.is_empty() {
        cap_end.min(total_len - 1)
    } else {
        end_s.parse::<u64>().ok()?.min(total_len - 1).min(cap_end)
    };
    (end >= start).then_some((start, end))
}

/// Extracts `(title, artist)` fallback from a track filename stem (e.g. `"01 - Artist - Title"`).
pub fn parse_track_title_artist(stem: &str) -> (String, String) {
    let trimmed = stem.trim();
    let digits_len = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    let without_num = if digits_len > 0 && digits_len <= 3 {
        let rest = trimmed[digits_len..].trim_start();
        rest.strip_prefix('-')
            .or_else(|| rest.strip_prefix('.'))
            .or_else(|| rest.strip_prefix('–'))
            .map(str::trim_start)
            .unwrap_or(trimmed)
    } else {
        trimmed
    };
    if let Some((artist, title)) = without_num
        .split_once(" - ")
        .or_else(|| without_num.split_once(" – "))
    {
        let a = artist.trim();
        let t = title.trim();
        if !a.is_empty() && !t.is_empty() {
            return (t.to_owned(), a.to_owned());
        }
    }
    (without_num.to_owned(), String::new())
}

fn find_folder_cover(dir: &Path) -> Option<(PathBuf, &'static str)> {
    const CANDIDATES: &[(&str, &str)] = &[
        ("cover.jpg", "image/jpeg"),
        ("cover.jpeg", "image/jpeg"),
        ("cover.png", "image/png"),
        ("cover.webp", "image/webp"),
        ("folder.jpg", "image/jpeg"),
        ("folder.png", "image/png"),
        ("front.jpg", "image/jpeg"),
        ("front.png", "image/png"),
        ("album.jpg", "image/jpeg"),
    ];
    for &(name, mime) in CANDIDATES {
        let p = dir.join(name);
        if p.is_file() {
            return Some((p, mime));
        }
    }
    None
}

fn hash_track_id(path: &Path) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.to_string_lossy().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn read_file_head(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let mut buf = Vec::new();
    file.take(limit).read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn clean_tag_value(raw: &str) -> Option<String> {
    let trimmed = raw.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Zero-dependency FLAC `VORBIS_COMMENT` metadata block parser.
fn parse_flac_vorbis_tags(head: &[u8]) -> ParsedAudioTags {
    let mut tags = ParsedAudioTags::default();
    if head.len() < 8 || &head[0..4] != b"fLaC" {
        return tags;
    }
    let mut pos = 4usize;
    while pos + 4 <= head.len() {
        let header_byte = head[pos];
        let is_last = (header_byte & 0x80) != 0;
        let block_type = header_byte & 0x7F;
        let block_len = ((head[pos + 1] as usize) << 16)
            | ((head[pos + 2] as usize) << 8)
            | head[pos + 3] as usize;
        pos += 4;
        if pos + block_len > head.len() {
            break;
        }
        if block_type == 4 {
            let block = &head[pos..pos + block_len];
            let mut cur = 0usize;
            if cur + 4 > block.len() {
                break;
            }
            let vendor_len =
                u32::from_le_bytes([block[cur], block[cur + 1], block[cur + 2], block[cur + 3]])
                    as usize;
            cur += 4;
            if cur + vendor_len + 4 > block.len() {
                break;
            }
            cur += vendor_len;
            let count =
                u32::from_le_bytes([block[cur], block[cur + 1], block[cur + 2], block[cur + 3]])
                    as usize;
            cur += 4;
            for _ in 0..count.min(128) {
                if cur + 4 > block.len() {
                    break;
                }
                let entry_len = u32::from_le_bytes([
                    block[cur],
                    block[cur + 1],
                    block[cur + 2],
                    block[cur + 3],
                ]) as usize;
                cur += 4;
                if cur + entry_len > block.len() {
                    break;
                }
                let entry_str = String::from_utf8_lossy(&block[cur..cur + entry_len]);
                cur += entry_len;
                if let Some((k, v)) = entry_str.split_once('=') {
                    let key_low = k.trim().to_ascii_lowercase();
                    match key_low.as_str() {
                        "title" if tags.title.is_none() => tags.title = clean_tag_value(v),
                        "artist" => tags.artist = clean_tag_value(v),
                        "albumartist" if tags.artist.is_none() => tags.artist = clean_tag_value(v),
                        "album" if tags.album.is_none() => tags.album = clean_tag_value(v),
                        _ => {}
                    }
                }
            }
            break;
        }
        pos += block_len;
        if is_last {
            break;
        }
    }
    tags
}

fn decode_synchsafe_u32(bytes: &[u8]) -> usize {
    if bytes.len() < 4 {
        return 0;
    }
    ((bytes[0] as usize & 0x7F) << 21)
        | ((bytes[1] as usize & 0x7F) << 14)
        | ((bytes[2] as usize & 0x7F) << 7)
        | (bytes[3] as usize & 0x7F)
}

fn decode_id3_text(payload: &[u8]) -> Option<String> {
    if payload.is_empty() {
        return None;
    }
    let encoding = payload[0];
    let body = &payload[1..];
    let decoded = match encoding {
        0 => body.iter().map(|&b| char::from(b)).collect::<String>(),
        1 => {
            if body.len() < 2 {
                return None;
            }
            let (le, rest) = if body[0] == 0xFF && body[1] == 0xFE {
                (true, &body[2..])
            } else if body[0] == 0xFE && body[1] == 0xFF {
                (false, &body[2..])
            } else {
                (true, body)
            };
            let units: Vec<u16> = rest
                .chunks_exact(2)
                .map(|c| {
                    if le {
                        u16::from_le_bytes([c[0], c[1]])
                    } else {
                        u16::from_be_bytes([c[0], c[1]])
                    }
                })
                .collect();
            String::from_utf16_lossy(&units)
        }
        2 => {
            let units: Vec<u16> = body
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        }
        3 => String::from_utf8_lossy(body).into_owned(),
        _ => return None,
    };
    clean_tag_value(&decoded)
}

/// Zero-dependency MP3 ID3v2.3 / ID3v2.4 metadata parser (`TIT2`, `TPE1`, `TALB`).
fn parse_id3v2_tags(head: &[u8]) -> ParsedAudioTags {
    let mut tags = ParsedAudioTags::default();
    if head.len() < 10 || &head[0..3] != b"ID3" {
        return tags;
    }
    let major = head[3];
    if major != 3 && major != 4 {
        return tags;
    }
    let flags = head[5];
    let tag_size = decode_synchsafe_u32(&head[6..10]);
    let limit = (10usize.saturating_add(tag_size)).min(head.len());
    let mut pos = 10usize;

    // Skip optional extended header
    if (flags & 0x40) != 0 && pos + 4 <= limit {
        let ext_len = if major == 4 {
            decode_synchsafe_u32(&head[pos..pos + 4])
        } else {
            u32::from_be_bytes([head[pos], head[pos + 1], head[pos + 2], head[pos + 3]]) as usize
                + 4
        };
        pos = pos.saturating_add(ext_len);
    }

    while pos + 10 <= limit {
        let frame_id = &head[pos..pos + 4];
        if frame_id[0] == 0 {
            break;
        }
        let frame_size = if major == 4 {
            decode_synchsafe_u32(&head[pos + 4..pos + 8])
        } else {
            u32::from_be_bytes([head[pos + 4], head[pos + 5], head[pos + 6], head[pos + 7]])
                as usize
        };
        pos += 10;
        if frame_size == 0 || pos + frame_size > limit {
            break;
        }
        let payload = &head[pos..pos + frame_size];
        pos += frame_size;

        match frame_id {
            b"TIT2" if tags.title.is_none() => tags.title = decode_id3_text(payload),
            b"TPE1" if tags.artist.is_none() => tags.artist = decode_id3_text(payload),
            b"TALB" if tags.album.is_none() => tags.album = decode_id3_text(payload),
            _ => {}
        }
        if tags.title.is_some() && tags.artist.is_some() && tags.album.is_some() {
            break;
        }
    }
    tags
}

fn read_audio_tags(path: &Path, ext: &str) -> ParsedAudioTags {
    if ext != "flac" && ext != "mp3" {
        return ParsedAudioTags::default();
    }
    let Some(head) = read_file_head(path, MAX_TAG_READ_BYTES) else {
        return ParsedAudioTags::default();
    };
    if ext == "flac" {
        parse_flac_vorbis_tags(&head)
    } else {
        parse_id3v2_tags(&head)
    }
}

struct ScanRoot<'a> {
    dir: &'a Path,
    label: &'a str,
    is_internal: bool,
}

/// UI-agnostic audio library scanner & handle resolver living in `ark-toolbox`.
/// Tracks indexed internal (`<data_root>/media`) and user-attached external folders safely
/// without loading audio bytes into memory.
#[derive(Debug, Default)]
pub struct AudioLibraryManager {
    index: RwLock<HashMap<String, AudioTrackHandle>>,
}

impl AudioLibraryManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn scan(
        &self,
        internal_dir: &Path,
        external_dirs: &[String],
    ) -> Result<AudioLibrarySnapshot, ArkError> {
        fs::create_dir_all(internal_dir)?;

        let mut folders = Vec::new();
        let mut tracks = Vec::new();
        let mut index = HashMap::new();

        let mut internal_count = 0usize;
        let internal_root = ScanRoot {
            dir: internal_dir,
            label: "ARK Library",
            is_internal: true,
        };
        Self::walk_dir(
            &internal_root,
            internal_dir,
            0,
            &mut tracks,
            &mut index,
            &mut internal_count,
        );
        folders.push(AudioFolderInfo {
            path: internal_dir.to_string_lossy().into_owned(),
            label: "ARK Library".to_owned(),
            is_internal: true,
            track_count: internal_count,
        });

        for ext_str in external_dirs {
            let ext_path = PathBuf::from(ext_str);
            if !ext_path.is_dir() {
                continue;
            }
            let label = ext_path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(ext_str)
                .to_owned();
            let mut ext_count = 0usize;
            let ext_root = ScanRoot {
                dir: &ext_path,
                label: &label,
                is_internal: false,
            };
            Self::walk_dir(
                &ext_root,
                &ext_path,
                0,
                &mut tracks,
                &mut index,
                &mut ext_count,
            );
            folders.push(AudioFolderInfo {
                path: ext_path.to_string_lossy().into_owned(),
                label,
                is_internal: false,
                track_count: ext_count,
            });
        }

        if let Ok(mut guard) = self.index.write() {
            *guard = index;
        }

        Ok(AudioLibrarySnapshot {
            internal_media_dir: internal_dir.to_string_lossy().into_owned(),
            folders,
            tracks,
        })
    }

    fn walk_dir(
        root: &ScanRoot<'_>,
        cur_dir: &Path,
        depth: usize,
        tracks: &mut Vec<AudioTrackInfo>,
        index: &mut HashMap<String, AudioTrackHandle>,
        count: &mut usize,
    ) {
        if depth > MAX_SCAN_DEPTH || tracks.len() >= MAX_SCAN_TRACKS {
            return;
        }
        let Ok(entries) = fs::read_dir(cur_dir) else {
            return;
        };
        let cover = find_folder_cover(cur_dir);
        let mut subdirs = Vec::new();
        let mut files = Vec::new();

        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                subdirs.push(path);
            } else if path.is_file() {
                files.push(path);
            }
        }
        files.sort();
        subdirs.sort();

        let fallback_album = if cur_dir == root.dir {
            root.label.to_owned()
        } else {
            cur_dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(root.label)
                .to_owned()
        };
        let folder_str = root.dir.to_string_lossy().into_owned();

        for file_path in files {
            if tracks.len() >= MAX_SCAN_TRACKS {
                break;
            }
            let ext = file_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let Some(mime_type) = audio_mime_for_ext(&ext) else {
                continue;
            };
            let size_bytes = file_path.metadata().map(|m| m.len()).unwrap_or(0);
            let stem = file_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Track");
            let (fallback_title, fallback_artist) = parse_track_title_artist(stem);
            let tags = read_audio_tags(&file_path, &ext);
            let title = tags.title.unwrap_or(fallback_title);
            let artist = tags.artist.unwrap_or(fallback_artist);
            let album = tags.album.unwrap_or_else(|| fallback_album.clone());
            let id = hash_track_id(&file_path);
            let has_cover = cover.is_some();
            let stream_url = format!("http://ark.localhost/media/{id}");
            let cover_url = has_cover.then(|| format!("http://ark.localhost/media/{id}/cover"));

            index.insert(
                id.clone(),
                AudioTrackHandle {
                    file_path,
                    mime_type,
                    cover_path: cover.as_ref().map(|(p, _)| p.clone()),
                    cover_mime: cover.as_ref().map(|(_, m)| *m),
                },
            );
            tracks.push(AudioTrackInfo {
                id,
                title,
                artist,
                album,
                folder_path: folder_str.clone(),
                folder_label: root.label.to_owned(),
                is_internal: root.is_internal,
                ext,
                size_bytes,
                has_cover,
                stream_url,
                cover_url,
            });
            *count += 1;
        }

        for sub in subdirs {
            Self::walk_dir(root, &sub, depth + 1, tracks, index, count);
        }
    }

    pub fn import_file_to_internal(
        &self,
        source_path: &Path,
        internal_dir: &Path,
    ) -> Result<PathBuf, ArkError> {
        if !source_path.is_file() {
            return Err(ArkError::EntryNotFound {
                package: "media".to_owned(),
                path: source_path.display().to_string(),
            });
        }
        let ext = source_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if audio_mime_for_ext(&ext).is_none() {
            return Err(ArkError::UnsupportedFormat {
                format: "audio",
                detail: format!(".{ext}"),
            });
        }
        fs::create_dir_all(internal_dir)?;
        let stem = source_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("track")
            .to_owned();
        let mut dst = internal_dir.join(format!("{stem}.{ext}"));
        let mut n = 1usize;
        while dst.exists() {
            dst = internal_dir.join(format!("{stem}-{n}.{ext}"));
            n += 1;
        }
        fs::copy(source_path, &dst)?;
        Ok(dst)
    }

    pub fn resolve(&self, track_id: &str) -> Option<AudioTrackHandle> {
        self.index
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(track_id)
            .cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_synchsafe(mut v: usize) -> [u8; 4] {
        let b3 = (v & 0x7F) as u8;
        v >>= 7;
        let b2 = (v & 0x7F) as u8;
        v >>= 7;
        let b1 = (v & 0x7F) as u8;
        v >>= 7;
        let b0 = (v & 0x7F) as u8;
        [b0, b1, b2, b3]
    }

    #[test]
    fn parses_flac_vorbis_comments_and_mp3_id3v2_tags() {
        // Build synthetic FLAC with VORBIS_COMMENT block (type 4, is_last = true)
        let mut vc = Vec::new();
        let vendor = b"ark-test";
        vc.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
        vc.extend_from_slice(vendor);
        let pairs = ["TITLE=Solar Wind", "ARTIST=ARK Ensemble", "ALBUM=Horizon"];
        vc.extend_from_slice(&(pairs.len() as u32).to_le_bytes());
        for p in pairs {
            vc.extend_from_slice(&(p.len() as u32).to_le_bytes());
            vc.extend_from_slice(p.as_bytes());
        }
        let mut flac = Vec::new();
        flac.extend_from_slice(b"fLaC");
        flac.push(0x80 | 4);
        let len = vc.len();
        flac.push(((len >> 16) & 0xFF) as u8);
        flac.push(((len >> 8) & 0xFF) as u8);
        flac.push((len & 0xFF) as u8);
        flac.extend_from_slice(&vc);

        let ft = parse_flac_vorbis_tags(&flac);
        assert_eq!(ft.title.as_deref(), Some("Solar Wind"));
        assert_eq!(ft.artist.as_deref(), Some("ARK Ensemble"));
        assert_eq!(ft.album.as_deref(), Some("Horizon"));

        // Build synthetic ID3v2.4 UTF-8 Cyrillic MP3 header
        let mut frames = Vec::new();
        for (id, val) in [
            (b"TIT2", "Ночная дорога"),
            (b"TPE1", "Композитор"),
            (b"TALB", "Атлас"),
        ] {
            let mut payload = vec![3u8]; // UTF-8
            payload.extend_from_slice(val.as_bytes());
            frames.extend_from_slice(id);
            frames.extend_from_slice(&encode_synchsafe(payload.len()));
            frames.extend_from_slice(&[0u8, 0u8]);
            frames.extend_from_slice(&payload);
        }
        let mut mp3 = Vec::new();
        mp3.extend_from_slice(b"ID3");
        mp3.push(4);
        mp3.push(0);
        mp3.push(0);
        mp3.extend_from_slice(&encode_synchsafe(frames.len()));
        mp3.extend_from_slice(&frames);

        let mt = parse_id3v2_tags(&mp3);
        assert_eq!(mt.title.as_deref(), Some("Ночная дорога"));
        assert_eq!(mt.artist.as_deref(), Some("Композитор"));
        assert_eq!(mt.album.as_deref(), Some("Атлас"));
    }

    #[test]
    fn scans_internal_and_external_folders_imports_files_and_resolves_handles() {
        let tmp = std::env::temp_dir().join("ark_toolbox_media_scan_test");
        let _ = fs::remove_dir_all(&tmp);
        let internal = tmp.join("internal");
        let external = tmp.join("external_music");
        fs::create_dir_all(&external).expect("mkdir ext");
        let sample = tmp.join("01 - Artist - Sample.wav");
        fs::write(&sample, b"RIFF0000WAVE").expect("write wav");
        fs::write(external.join("cover.png"), b"\x89PNG").expect("write cover");
        fs::write(external.join("02 - Synth - Echo.ogg"), b"OggS").expect("write ogg");

        let mgr = AudioLibraryManager::new();
        let imported = mgr
            .import_file_to_internal(&sample, &internal)
            .expect("import wav");
        assert!(imported.exists());

        let snap = mgr
            .scan(&internal, &[external.to_string_lossy().into_owned()])
            .expect("scan");
        assert_eq!(snap.folders.len(), 2);
        assert_eq!(snap.tracks.len(), 2);

        let ogg = snap
            .tracks
            .iter()
            .find(|t| t.ext == "ogg")
            .expect("found ogg");
        assert_eq!(ogg.artist, "Synth");
        assert_eq!(ogg.title, "Echo");
        assert!(ogg.has_cover);

        let handle = mgr.resolve(&ogg.id).expect("resolve handle");
        assert_eq!(handle.mime_type, "audio/ogg");
        assert!(handle.cover_path.is_some());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parses_http_byte_ranges_with_chunk_cap() {
        assert_eq!(parse_byte_range("bytes=4-9", 20, 1024), Some((4, 9)));
        assert_eq!(parse_byte_range("bytes=10-", 100, 16), Some((10, 25)));
        assert_eq!(parse_byte_range("bytes=-5", 20, 1024), Some((15, 19)));
        assert_eq!(parse_byte_range("bytes=50-", 20, 1024), None);
    }
}
