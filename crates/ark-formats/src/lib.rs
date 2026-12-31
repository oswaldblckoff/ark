pub mod epub;
pub mod markdown;
pub mod model;
pub mod pdf;
pub mod sanitize;
pub mod zim;

pub use epub::EpubPackageReader;
pub use markdown::{MarkdownPackageReader, extract_markdown_tags};
pub use model::{
    EntrySummary, ExtractedLink, LinkKind, NormalizedDocument, OutlineHeading, PackageFormat,
    PackageMetadata, PackageReader, RawAsset, SourceProvenance, derive_document_id,
};
pub use pdf::PdfPackageReader;
pub use sanitize::{
    SanitizedHtml, extract_indexable_text_and_headings, resolve_relative_virtual_path,
    sanitize_and_rewrite_html,
};
pub use zim::ZimPackageReader;
