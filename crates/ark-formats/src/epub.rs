use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::io::{Cursor, Read, Seek};
use std::path::Path;
use std::sync::Mutex;

use ark_types::{ArkError, PackageId};
use ark_vfs::VirtualPath;
use zip::ZipArchive;

use crate::model::{
    EntrySummary, NormalizedDocument, PackageFormat, PackageMetadata, PackageReader, RawAsset,
    SourceProvenance, derive_document_id,
};
use crate::sanitize::{resolve_relative_virtual_path, sanitize_and_rewrite_html};

/// Per-chapter / asset decompression limit inside EPUB ZIP containers (16 MiB).
const MAX_EPUB_ENTRY_BYTES: u64 = 16 * 1024 * 1024;

trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

#[derive(Debug, Clone)]
struct SpineChapter {
    zip_path: String,
    title: String,
    mime_type: String,
}

/// Zero-copy EPUB 2 / EPUB 3 package reader reading chapters and media directly out of the `.epub`
/// ZIP container without extracting files onto disk.
pub struct EpubPackageReader {
    archive: Mutex<ZipArchive<Box<dyn ReadSeek>>>,
    chapters: Vec<SpineChapter>,
    mime_by_path: HashMap<String, String>,
    metadata: PackageMetadata,
}

impl fmt::Debug for EpubPackageReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EpubPackageReader")
            .field("metadata", &self.metadata)
            .field("chapter_count", &self.chapters.len())
            .finish()
    }
}

impl EpubPackageReader {
    pub fn open_file(package_id: PackageId, path: impl AsRef<Path>) -> Result<Self, ArkError> {
        let file = File::open(path.as_ref())?;
        let archive_bytes = file.metadata()?.len();
        Self::open_stream(package_id, Box::new(file), archive_bytes)
    }

    pub fn open_bytes(package_id: PackageId, bytes: Vec<u8>) -> Result<Self, ArkError> {
        let len = u64::try_from(bytes.len()).unwrap_or(0);
        Self::open_stream(package_id, Box::new(Cursor::new(bytes)), len)
    }

    fn open_stream(
        package_id: PackageId,
        stream: Box<dyn ReadSeek>,
        archive_bytes: u64,
    ) -> Result<Self, ArkError> {
        let mut zip = ZipArchive::new(stream).map_err(|e| ArkError::CorruptArchive {
            format: "epub",
            reason: format!("invalid EPUB zip container: {e}"),
        })?;

        let container_xml = Self::read_zip_utf8(&mut zip, "META-INF/container.xml")?;
        let opf_path =
            extract_xml_attr(&container_xml, "rootfile", "full-path").ok_or_else(|| {
                ArkError::CorruptArchive {
                    format: "epub",
                    reason: "META-INF/container.xml missing rootfile full-path".into(),
                }
            })?;

        let opf_xml = Self::read_zip_utf8(&mut zip, &opf_path)?;
        let title = extract_xml_tag_text(&opf_xml, "dc:title")
            .or_else(|| extract_xml_tag_text(&opf_xml, "title"))
            .unwrap_or_else(|| package_id.as_str().to_owned());
        let creator = extract_xml_tag_text(&opf_xml, "dc:creator");
        let language = extract_xml_tag_text(&opf_xml, "dc:language");
        let license = extract_xml_tag_text(&opf_xml, "dc:rights");

        let mut manifest_by_id: HashMap<String, (String, String)> = HashMap::new();
        let mut mime_by_path: HashMap<String, String> = HashMap::new();

        for tag in find_xml_elements(&opf_xml, "item") {
            if let (Some(id), Some(href)) = (
                extract_attr_from_tag(tag, "id"),
                extract_attr_from_tag(tag, "href"),
            ) {
                let media_type = extract_attr_from_tag(tag, "media-type")
                    .unwrap_or_else(|| "application/octet-stream".to_owned());
                if let Some(resolved) = resolve_relative_virtual_path(&opf_path, &href) {
                    mime_by_path.insert(resolved.clone(), media_type.clone());
                    manifest_by_id.insert(id, (resolved, media_type));
                }
            }
        }

        let mut chapters = Vec::new();
        for (idx, tag) in find_xml_elements(&opf_xml, "itemref")
            .into_iter()
            .enumerate()
        {
            if let Some(idref) = extract_attr_from_tag(tag, "idref")
                && let Some((zip_path, mime_type)) = manifest_by_id.get(&idref)
            {
                chapters.push(SpineChapter {
                    zip_path: zip_path.clone(),
                    title: format!("Chapter {}", idx + 1),
                    mime_type: mime_type.clone(),
                });
            }
        }

        if chapters.is_empty() {
            return Err(ArkError::CorruptArchive {
                format: "epub",
                reason: "EPUB spine contains zero readable items".into(),
            });
        }

        let main_entry_path = chapters.first().map(|c| c.zip_path.clone());
        let entry_count = u32::try_from(chapters.len()).unwrap_or(u32::MAX);

        Ok(Self {
            archive: Mutex::new(zip),
            chapters,
            mime_by_path,
            metadata: PackageMetadata {
                package_id,
                format: PackageFormat::Epub,
                title,
                language,
                license,
                creator,
                entry_count,
                main_entry_path,
                archive_bytes,
            },
        })
    }

    fn read_zip_bytes(
        zip: &mut ZipArchive<Box<dyn ReadSeek>>,
        entry_name: &str,
    ) -> Result<Vec<u8>, ArkError> {
        let entry = zip
            .by_name(entry_name)
            .map_err(|_| ArkError::EntryNotFound {
                package: "epub".into(),
                path: entry_name.to_owned(),
            })?;
        if entry.size() > MAX_EPUB_ENTRY_BYTES {
            return Err(ArkError::DecompressionLimitExceeded {
                limit: usize::try_from(MAX_EPUB_ENTRY_BYTES).unwrap_or(usize::MAX),
            });
        }
        let mut bounded = entry.take(MAX_EPUB_ENTRY_BYTES + 1);
        let mut buf = Vec::new();
        bounded.read_to_end(&mut buf)?;
        if u64::try_from(buf.len()).unwrap_or(u64::MAX) > MAX_EPUB_ENTRY_BYTES {
            return Err(ArkError::DecompressionLimitExceeded {
                limit: usize::try_from(MAX_EPUB_ENTRY_BYTES).unwrap_or(usize::MAX),
            });
        }
        Ok(buf)
    }

    fn read_zip_utf8(
        zip: &mut ZipArchive<Box<dyn ReadSeek>>,
        entry_name: &str,
    ) -> Result<String, ArkError> {
        let bytes = Self::read_zip_bytes(zip, entry_name)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

fn find_xml_elements<'a>(xml: &'a str, tag_name: &str) -> Vec<&'a str> {
    let mut found = Vec::new();
    let needle = format!("<{tag_name}");
    let mut rest = xml;
    while let Some(pos) = rest.find(&needle) {
        let after = &rest[pos..];
        let next_char = after.as_bytes().get(needle.len()).copied();
        if matches!(next_char, Some(b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>'))
            && let Some(end) = after.find('>')
        {
            found.push(&after[..=end]);
            rest = &after[end + 1..];
            continue;
        }
        rest = &after[needle.len()..];
    }
    found
}

fn extract_attr_from_tag(tag: &str, attr_name: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let pattern = format!("{attr_name}={quote}");
        if let Some(start) = tag.find(&pattern) {
            let val_rest = &tag[start + pattern.len()..];
            if let Some(end) = val_rest.find(quote) {
                return Some(val_rest[..end].trim().to_owned());
            }
        }
    }
    None
}

fn extract_xml_attr(xml: &str, tag_name: &str, attr_name: &str) -> Option<String> {
    find_xml_elements(xml, tag_name)
        .into_iter()
        .find_map(|t| extract_attr_from_tag(t, attr_name))
}

fn extract_xml_tag_text(xml: &str, tag_name: &str) -> Option<String> {
    let open_prefix = format!("<{tag_name}");
    let close_tag = format!("</{tag_name}>");
    let start = xml.find(&open_prefix)?;
    let after_open = &xml[start..];
    let gt = after_open.find('>')?;
    let inner_rest = &after_open[gt + 1..];
    let end = inner_rest.find(&close_tag)?;
    let text = inner_rest[..end].trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_owned())
    }
}

impl PackageReader for EpubPackageReader {
    fn metadata(&self) -> &PackageMetadata {
        &self.metadata
    }

    fn read_document(&self, entry_path: &str) -> Result<NormalizedDocument, ArkError> {
        let target = if entry_path.trim().is_empty() {
            self.metadata.main_entry_path.as_deref().unwrap_or("")
        } else {
            entry_path
        };
        let vpath = VirtualPath::parse(target)?;

        let raw_xhtml = {
            let mut guard = self
                .archive
                .lock()
                .map_err(|_| std::io::Error::other("epub archive mutex poisoned"))?;
            Self::read_zip_utf8(&mut guard, vpath.as_str()).map_err(|e| match e {
                ArkError::EntryNotFound { path, .. } => ArkError::EntryNotFound {
                    package: self.metadata.package_id.to_string(),
                    path,
                },
                other => other,
            })?
        };

        let sanitized =
            sanitize_and_rewrite_html(&raw_xhtml, &self.metadata.package_id, vpath.as_str());
        let chapter_fallback = self
            .chapters
            .iter()
            .find(|c| c.zip_path == vpath.as_str())
            .map(|c| c.title.clone())
            .unwrap_or_else(|| self.metadata.title.clone());
        let title = sanitized
            .outline
            .first()
            .map(|h| h.text.clone())
            .unwrap_or(chapter_fallback);
        let document_id = derive_document_id(&self.metadata.package_id, vpath.as_str())?;

        Ok(NormalizedDocument {
            document_id,
            package_id: self.metadata.package_id.clone(),
            title,
            entry_path: vpath.as_str().to_owned(),
            mime_type: "text/html; charset=utf-8".to_owned(),
            safe_html: sanitized.safe_html,
            outline: sanitized.outline,
            links: sanitized.links,
            tags: Vec::new(),
            provenance: SourceProvenance {
                package_id: self.metadata.package_id.clone(),
                format: PackageFormat::Epub,
                entry_path: vpath.as_str().to_owned(),
                source_title: self.metadata.title.clone(),
                license: self.metadata.license.clone(),
                creator: self.metadata.creator.clone(),
                language: self.metadata.language.clone(),
            },
        })
    }

    fn read_raw_asset(&self, asset_path: &str) -> Result<RawAsset, ArkError> {
        let vpath = VirtualPath::parse(asset_path)?;
        let bytes = {
            let mut guard = self
                .archive
                .lock()
                .map_err(|_| std::io::Error::other("epub archive mutex poisoned"))?;
            Self::read_zip_bytes(&mut guard, vpath.as_str()).map_err(|e| match e {
                ArkError::EntryNotFound { path, .. } => ArkError::EntryNotFound {
                    package: self.metadata.package_id.to_string(),
                    path,
                },
                other => other,
            })?
        };
        let mime_type = self
            .mime_by_path
            .get(vpath.as_str())
            .cloned()
            .unwrap_or_else(|| "application/octet-stream".to_owned());
        Ok(RawAsset {
            entry_path: vpath.as_str().to_owned(),
            mime_type,
            bytes,
        })
    }

    fn list_entries(&self, offset: u32, limit: u32) -> Result<Vec<EntrySummary>, ArkError> {
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        let count = usize::try_from(limit.min(200)).unwrap_or(200);
        let items = self
            .chapters
            .iter()
            .skip(start)
            .take(count)
            .map(|ch| EntrySummary {
                entry_path: ch.zip_path.clone(),
                title: ch.title.clone(),
                mime_type: ch.mime_type.clone(),
                is_redirect: false,
            })
            .collect();
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn build_synthetic_epub() -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zw = ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default();

            zw.start_file("META-INF/container.xml", opts)
                .expect("start container");
            zw.write_all(
                br#"<?xml version="1.0"?>
                <container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
                  <rootfiles>
                    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
                  </rootfiles>
                </container>"#,
            )
            .expect("write container");

            zw.start_file("OEBPS/content.opf", opts).expect("start opf");
            zw.write_all(
                br#"<?xml version="1.0" encoding="utf-8"?>
                <package version="3.0">
                  <metadata>
                    <dc:title>Field Botany Handbook</dc:title>
                    <dc:creator>ARK Press</dc:creator>
                    <dc:language>en</dc:language>
                    <dc:rights>CC-BY-4.0</dc:rights>
                  </metadata>
                  <manifest>
                    <item id="ch1" href="text/ch1.xhtml" media-type="application/xhtml+xml"/>
                    <item id="leaf" href="images/leaf.png" media-type="image/png"/>
                  </manifest>
                  <spine>
                    <itemref idref="ch1"/>
                  </spine>
                </package>"#,
            )
            .expect("write opf");

            zw.start_file("OEBPS/text/ch1.xhtml", opts)
                .expect("start ch1");
            zw.write_all(
                br#"<html><body><h1>Edible Plants</h1><script>evil()</script><p>Identify leaf veins:</p><img src="../images/leaf.png"/></body></html>"#,
            )
            .expect("write ch1");

            zw.start_file("OEBPS/images/leaf.png", opts)
                .expect("start img");
            zw.write_all(b"PNG_LEAF_BYTES").expect("write img");
            zw.finish().expect("finish zip");
        }
        cursor.into_inner()
    }

    #[test]
    fn reads_epub_spine_sanitizes_xhtml_and_streams_embedded_images() {
        let epub_bytes = build_synthetic_epub();
        let pkg = PackageId::parse("books.botany").expect("valid id");
        let reader = EpubPackageReader::open_bytes(pkg, epub_bytes).expect("open epub");

        assert_eq!(reader.metadata().title, "Field Botany Handbook");
        assert_eq!(reader.metadata().license.as_deref(), Some("CC-BY-4.0"));
        assert_eq!(reader.metadata().entry_count, 1);

        let doc = reader.read_document("").expect("open first spine chapter");
        assert_eq!(doc.title, "Edible Plants");
        assert!(!doc.safe_html.contains("<script"));
        assert!(
            doc.safe_html
                .contains("http://ark.localhost/pkg/books.botany/asset/OEBPS/images/leaf.png")
        );

        let img = reader
            .read_raw_asset("OEBPS/images/leaf.png")
            .expect("stream image from zip");
        assert_eq!(img.mime_type, "image/png");
        assert_eq!(img.bytes, b"PNG_LEAF_BYTES");
    }
}
