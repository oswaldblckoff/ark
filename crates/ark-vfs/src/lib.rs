use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ark_types::ArkError;
use serde::{Deserialize, Serialize};

/// Default per-chunk read ceiling (16 MiB) preventing accidental full-archive loads into RAM.
pub const DEFAULT_MAX_CHUNK_READ_BYTES: usize = 16 * 1024 * 1024;

/// Normalized archive-internal path protected against traversal (`..`), null bytes, and drive roots.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VirtualPath(String);

impl VirtualPath {
    pub fn parse(raw: &str) -> Result<Self, ArkError> {
        if raw.is_empty() || raw.contains('\0') || raw.contains('\\') {
            return Err(ArkError::InvalidVirtualPath {
                path: raw.to_owned(),
                reason: "path must be non-empty and use forward slashes without null bytes",
            });
        }
        let trimmed = raw.trim_start_matches('/');
        if trimmed.is_empty() || trimmed.contains(':') {
            return Err(ArkError::InvalidVirtualPath {
                path: raw.to_owned(),
                reason: "root-only paths and drive/scheme colons are forbidden",
            });
        }
        let mut clean_segments = Vec::new();
        for seg in trimmed.split('/') {
            if seg.is_empty() || seg == "." || seg == ".." {
                return Err(ArkError::InvalidVirtualPath {
                    path: raw.to_owned(),
                    reason: "dot, empty, or parent ('..') segments are forbidden",
                });
            }
            clean_segments.push(seg);
        }
        Ok(Self(clean_segments.join("/")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Random-access archive byte source supporting bounded offset reads without unpacking archives.
pub trait ArchiveSource: Send + Sync {
    fn size_bytes(&self) -> u64;

    fn max_read_bytes(&self) -> usize {
        DEFAULT_MAX_CHUNK_READ_BYTES
    }

    fn read_at(&self, offset: u64, len: usize) -> Result<Vec<u8>, ArkError>;
}

fn verify_bounds(offset: u64, len: usize, size: u64, limit: usize) -> Result<(), ArkError> {
    if len > limit {
        return Err(ArkError::ReadLimitExceeded {
            requested: len,
            limit,
        });
    }
    let end = offset
        .checked_add(u64::try_from(len).unwrap_or(u64::MAX))
        .ok_or(ArkError::OutOfBoundsRead { offset, len, size })?;
    if end > size {
        return Err(ArkError::OutOfBoundsRead { offset, len, size });
    }
    Ok(())
}

/// In-memory archive source for unit tests and compact buffers.
#[derive(Debug, Clone)]
pub struct MemoryArchiveSource {
    bytes: Vec<u8>,
    max_read: usize,
}

impl MemoryArchiveSource {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            max_read: DEFAULT_MAX_CHUNK_READ_BYTES,
        }
    }

    pub fn with_max_read(mut self, max_read: usize) -> Self {
        self.max_read = max_read;
        self
    }
}

impl ArchiveSource for MemoryArchiveSource {
    fn size_bytes(&self) -> u64 {
        u64::try_from(self.bytes.len()).unwrap_or(u64::MAX)
    }

    fn max_read_bytes(&self) -> usize {
        self.max_read
    }

    fn read_at(&self, offset: u64, len: usize) -> Result<Vec<u8>, ArkError> {
        verify_bounds(offset, len, self.size_bytes(), self.max_read)?;
        let start = usize::try_from(offset).map_err(|_| ArkError::OutOfBoundsRead {
            offset,
            len,
            size: self.size_bytes(),
        })?;
        Ok(self.bytes[start..start + len].to_vec())
    }
}

/// File-backed archive source performing bounded positional seeks without reading the entire file.
#[derive(Debug)]
pub struct FileArchiveSource {
    path: PathBuf,
    size: u64,
    max_read: usize,
    handle: Mutex<File>,
}

impl FileArchiveSource {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ArkError> {
        let path_buf = path.as_ref().to_path_buf();
        let file = File::open(&path_buf)?;
        let size = file.metadata()?.len();
        Ok(Self {
            path: path_buf,
            size,
            max_read: DEFAULT_MAX_CHUNK_READ_BYTES,
            handle: Mutex::new(file),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl ArchiveSource for FileArchiveSource {
    fn size_bytes(&self) -> u64 {
        self.size
    }

    fn max_read_bytes(&self) -> usize {
        self.max_read
    }

    fn read_at(&self, offset: u64, len: usize) -> Result<Vec<u8>, ArkError> {
        verify_bounds(offset, len, self.size, self.max_read)?;
        let mut guard = self
            .handle
            .lock()
            .map_err(|_| std::io::Error::other("archive file mutex poisoned"))?;
        guard.seek(SeekFrom::Start(offset))?;
        let mut buf = vec![0u8; len];
        guard.read_exact(&mut buf)?;
        Ok(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal_in_virtual_paths() {
        assert_eq!(
            VirtualPath::parse("/articles/physics/gravity.html")
                .expect("clean virtual path")
                .as_str(),
            "articles/physics/gravity.html"
        );
        assert!(VirtualPath::parse("../etc/passwd").is_err());
        assert!(VirtualPath::parse("articles/../secret").is_err());
        assert!(VirtualPath::parse("C:\\Windows\\System32").is_err());
    }

    #[test]
    fn enforces_offset_bounds_and_chunk_limit() {
        let src = MemoryArchiveSource::new(b"0123456789ABCDEF".to_vec()).with_max_read(8);
        assert_eq!(src.read_at(4, 6).expect("bounded read"), b"456789");
        assert!(matches!(
            src.read_at(0, 9),
            Err(ArkError::ReadLimitExceeded { .. })
        ));
        assert!(matches!(
            src.read_at(12, 6),
            Err(ArkError::OutOfBoundsRead { .. })
        ));
    }
}
