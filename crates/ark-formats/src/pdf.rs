use std::fmt;
use std::fs;
use std::path::Path;

use ark_types::{ArkError, PackageId};
use lopdf::Document;

use crate::model::{
    EntrySummary, ExtractedLink, LinkKind, NormalizedDocument, OutlineHeading, PackageFormat,
    PackageMetadata, PackageReader, RawAsset, SourceProvenance, derive_document_id,
};

/// Pure-Rust PDF package reader exposing each PDF page (`page/1`..`page/N`) as an addressable,
/// full-text indexable document without external C libraries.
pub struct PdfPackageReader {
    doc: Document,
    page_numbers: Vec<u32>,
    metadata: PackageMetadata,
}

impl fmt::Debug for PdfPackageReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PdfPackageReader")
            .field("metadata", &self.metadata)
            .field("page_count", &self.page_numbers.len())
            .finish()
    }
}

impl PdfPackageReader {
    pub fn open_file(package_id: PackageId, path: impl AsRef<Path>) -> Result<Self, ArkError> {
        let archive_bytes = fs::metadata(path.as_ref())?.len();
        let fallback_title = path
            .as_ref()
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(package_id.as_str())
            .to_owned();
        let doc = Document::load(path.as_ref()).map_err(|e| ArkError::CorruptArchive {
            format: "pdf",
            reason: format!("failed to parse PDF: {e}"),
        })?;
        Self::from_lopdf(package_id, doc, archive_bytes, fallback_title)
    }

    pub fn open_bytes(
        package_id: PackageId,
        bytes: &[u8],
        fallback_title: impl Into<String>,
    ) -> Result<Self, ArkError> {
        let archive_bytes = u64::try_from(bytes.len()).unwrap_or(0);
        let doc = Document::load_mem(bytes).map_err(|e| ArkError::CorruptArchive {
            format: "pdf",
            reason: format!("failed to parse in-memory PDF: {e}"),
        })?;
        Self::from_lopdf(package_id, doc, archive_bytes, fallback_title.into())
    }

    fn from_lopdf(
        package_id: PackageId,
        doc: Document,
        archive_bytes: u64,
        fallback_title: String,
    ) -> Result<Self, ArkError> {
        let page_numbers: Vec<u32> = doc.get_pages().into_keys().collect();
        if page_numbers.is_empty() {
            return Err(ArkError::CorruptArchive {
                format: "pdf",
                reason: "PDF contains zero pages".into(),
            });
        }

        let (info_title, info_author) = Self::extract_info_strings(&doc);
        let title = info_title.unwrap_or(fallback_title);
        let main_entry_path = page_numbers.first().map(|p| format!("page/{p}"));
        let entry_count = u32::try_from(page_numbers.len()).unwrap_or(u32::MAX);

        Ok(Self {
            doc,
            page_numbers,
            metadata: PackageMetadata {
                package_id,
                format: PackageFormat::Pdf,
                title,
                language: None,
                license: None,
                creator: info_author,
                entry_count,
                main_entry_path,
                archive_bytes,
            },
        })
    }

    fn extract_info_strings(doc: &Document) -> (Option<String>, Option<String>) {
        let Ok(info_ref) = doc.trailer.get(b"Info") else {
            return (None, None);
        };
        let dict_opt = match info_ref {
            lopdf::Object::Reference(id) => doc.get_object(*id).ok().and_then(|o| o.as_dict().ok()),
            lopdf::Object::Dictionary(d) => Some(d),
            _ => None,
        };
        let Some(dict) = dict_opt else {
            return (None, None);
        };

        let read_str = |key: &[u8]| -> Option<String> {
            let obj = dict.get(key).ok()?;
            let bytes = obj.as_str().ok()?;
            let s = String::from_utf8_lossy(bytes).trim().to_owned();
            if s.is_empty() { None } else { Some(s) }
        };

        (read_str(b"Title"), read_str(b"Author"))
    }
}

fn escape_html_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

impl PackageReader for PdfPackageReader {
    fn metadata(&self) -> &PackageMetadata {
        &self.metadata
    }

    fn read_document(&self, entry_path: &str) -> Result<NormalizedDocument, ArkError> {
        let trimmed = entry_path.trim().trim_start_matches('/');
        let page_num: u32 = if trimmed.is_empty() {
            self.page_numbers.first().copied().unwrap_or(1)
        } else if let Some(num_str) = trimmed.strip_prefix("page/") {
            num_str
                .parse::<u32>()
                .map_err(|_| ArkError::EntryNotFound {
                    package: self.metadata.package_id.to_string(),
                    path: entry_path.to_owned(),
                })?
        } else {
            return Err(ArkError::EntryNotFound {
                package: self.metadata.package_id.to_string(),
                path: entry_path.to_owned(),
            });
        };

        let Some(pos) = self.page_numbers.iter().position(|&p| p == page_num) else {
            return Err(ArkError::EntryNotFound {
                package: self.metadata.package_id.to_string(),
                path: entry_path.to_owned(),
            });
        };

        let extracted = self.doc.extract_text(&[page_num]).unwrap_or_default();
        let canonical_path = format!("page/{page_num}");
        let total_pages = self.page_numbers.len();
        let page_title = format!("{} — Page {page_num} of {total_pages}", self.metadata.title);

        let mut html = format!(
            "<section class=\"ark-pdf-page\"><h1 id=\"ark-h-1\">{}</h1>",
            escape_html_text(&page_title)
        );
        for para in extracted.split("\n\n") {
            let clean = para.trim();
            if !clean.is_empty() {
                html.push_str("<p>");
                html.push_str(&escape_html_text(clean));
                html.push_str("</p>");
            }
        }

        let mut links = Vec::new();
        html.push_str("<nav class=\"ark-pdf-pager\">");
        if pos > 0 {
            let prev = format!("page/{}", self.page_numbers[pos - 1]);
            html.push_str(&format!(
                "<a href=\"#entry:{prev}\" data-ark-entry=\"{prev}\">Previous Page</a> "
            ));
            links.push(ExtractedLink {
                target: prev,
                label: "Previous Page".into(),
                kind: LinkKind::InternalEntry,
            });
        }
        if pos + 1 < total_pages {
            let next = format!("page/{}", self.page_numbers[pos + 1]);
            html.push_str(&format!(
                "<a href=\"#entry:{next}\" data-ark-entry=\"{next}\">Next Page</a>"
            ));
            links.push(ExtractedLink {
                target: next,
                label: "Next Page".into(),
                kind: LinkKind::InternalEntry,
            });
        }
        html.push_str("</nav></section>");

        let document_id = derive_document_id(&self.metadata.package_id, &canonical_path)?;
        Ok(NormalizedDocument {
            document_id,
            package_id: self.metadata.package_id.clone(),
            title: page_title.clone(),
            entry_path: canonical_path.clone(),
            mime_type: "text/html; charset=utf-8".to_owned(),
            safe_html: html,
            outline: vec![OutlineHeading {
                level: 1,
                text: page_title,
                anchor: "ark-h-1".into(),
            }],
            links,
            tags: Vec::new(),
            provenance: SourceProvenance {
                package_id: self.metadata.package_id.clone(),
                format: PackageFormat::Pdf,
                entry_path: canonical_path,
                source_title: self.metadata.title.clone(),
                license: self.metadata.license.clone(),
                creator: self.metadata.creator.clone(),
                language: self.metadata.language.clone(),
            },
        })
    }

    fn read_raw_asset(&self, asset_path: &str) -> Result<RawAsset, ArkError> {
        Err(ArkError::EntryNotFound {
            package: self.metadata.package_id.to_string(),
            path: asset_path.to_owned(),
        })
    }

    fn list_entries(&self, offset: u32, limit: u32) -> Result<Vec<EntrySummary>, ArkError> {
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        let count = usize::try_from(limit.min(200)).unwrap_or(200);
        let items = self
            .page_numbers
            .iter()
            .skip(start)
            .take(count)
            .map(|&p| EntrySummary {
                entry_path: format!("page/{p}"),
                title: format!("{} — Page {p}", self.metadata.title),
                mime_type: "text/plain; charset=utf-8".to_owned(),
                is_redirect: false,
            })
            .collect();
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use lopdf::content::{Content, Operation};
    use lopdf::{Object, Stream, dictionary};

    use super::*;

    fn build_synthetic_pdf() -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
        });
        let resources_id = doc.add_object(dictionary! {
            "Font" => dictionary! {
                "F1" => font_id,
            },
        });
        let content = Content {
            operations: vec![
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 12.into()]),
                Operation::new("Td", vec![50.into(), 700.into()]),
                Operation::new(
                    "Tj",
                    vec![Object::string_literal(
                        "Emergency Radio Frequencies 146.520 MHz",
                    )],
                ),
                Operation::new("ET", vec![]),
            ],
        };
        let content_id = doc.add_object(Stream::new(
            dictionary! {},
            content.encode().expect("encode pdf ops"),
        ));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Contents" => content_id,
            "Resources" => resources_id,
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page_id.into()],
                "Count" => 1,
            }),
        );
        let info_id = doc.add_object(dictionary! {
            "Title" => Object::string_literal("VHF Field Manual"),
            "Author" => Object::string_literal("ARK Radio Corps"),
        });
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);
        doc.trailer.set("Info", info_id);

        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).expect("serialize pdf");
        bytes
    }

    #[test]
    fn extracts_pdf_metadata_and_page_text_cleanly() {
        let pdf_bytes = build_synthetic_pdf();
        let pkg = PackageId::parse("manuals.vhf").expect("valid id");
        let reader =
            PdfPackageReader::open_bytes(pkg, &pdf_bytes, "fallback").expect("open synthetic pdf");

        assert_eq!(reader.metadata().title, "VHF Field Manual");
        assert_eq!(
            reader.metadata().creator.as_deref(),
            Some("ARK Radio Corps")
        );
        assert_eq!(reader.metadata().entry_count, 1);

        let page1 = reader.read_document("page/1").expect("extract page 1");
        assert!(page1.safe_html.contains("146.520 MHz"));
        assert_eq!(reader.list_entries(0, 10).expect("list pages").len(), 1);
    }
}
