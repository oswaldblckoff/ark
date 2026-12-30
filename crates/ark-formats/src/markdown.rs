use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use ark_types::{ArkError, PackageId};
use ark_vfs::VirtualPath;
use pulldown_cmark::{Options, Parser, html};

use crate::model::{
    EntrySummary, NormalizedDocument, PackageFormat, PackageMetadata, PackageReader, RawAsset,
    SourceProvenance, derive_document_id,
};
use crate::sanitize::sanitize_and_rewrite_html;

/// Hard single-file size limit (16 MiB) for direct Markdown / local asset reads.
const MAX_LOCAL_ASSET_BYTES: u64 = 16 * 1024 * 1024;

/// Local Markdown file or directory reader powering both documentation packs and Personal Vaults.
#[derive(Debug)]
pub struct MarkdownPackageReader {
    root_dir: PathBuf,
    entries: BTreeMap<String, PathBuf>,
    metadata: PackageMetadata,
}

impl MarkdownPackageReader {
    pub fn open_path(package_id: PackageId, path: impl AsRef<Path>) -> Result<Self, ArkError> {
        let canonical = fs::canonicalize(path.as_ref())?;
        let mut entries = BTreeMap::new();
        let mut total_bytes = 0u64;
        let root_dir: PathBuf;

        if canonical.is_file() {
            root_dir = canonical
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| canonical.clone());
            let file_name = canonical
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("index.md")
                .to_owned();
            total_bytes = canonical.metadata()?.len();
            entries.insert(file_name, canonical);
        } else {
            root_dir = canonical.clone();
            Self::scan_markdown_tree(&root_dir, &root_dir, &mut entries, &mut total_bytes)?;
        }

        let main_entry_path = if entries.contains_key("README.md") {
            Some("README.md".to_owned())
        } else if entries.contains_key("index.md") {
            Some("index.md".to_owned())
        } else {
            entries.keys().next().cloned()
        };

        let folder_title = root_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(package_id.as_str())
            .to_owned();

        let entry_count = u32::try_from(entries.len()).unwrap_or(u32::MAX);
        Ok(Self {
            root_dir,
            entries,
            metadata: PackageMetadata {
                package_id,
                format: PackageFormat::Markdown,
                title: folder_title,
                language: None,
                license: None,
                creator: None,
                entry_count,
                main_entry_path,
                archive_bytes: total_bytes,
            },
        })
    }

    fn scan_markdown_tree(
        root: &Path,
        dir: &Path,
        entries: &mut BTreeMap<String, PathBuf>,
        total_bytes: &mut u64,
    ) -> Result<(), ArkError> {
        for item in fs::read_dir(dir)? {
            let item = item?;
            let file_type = item.file_type()?;
            if file_type.is_symlink() {
                continue;
            }
            let path = item.path();
            if file_type.is_dir() {
                let name = item.file_name();
                if name.to_string_lossy().starts_with('.') {
                    continue;
                }
                Self::scan_markdown_tree(root, &path, entries, total_bytes)?;
            } else if file_type.is_file() {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(ext.as_str(), "md" | "markdown")
                    && let Ok(rel) = path.strip_prefix(root)
                {
                    let vpath = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("/");
                    if VirtualPath::parse(&vpath).is_ok() {
                        *total_bytes = total_bytes.saturating_add(item.metadata()?.len());
                        entries.insert(vpath, path);
                    }
                }
            }
        }
        Ok(())
    }

    fn resolve_confined_file(&self, vpath: &VirtualPath) -> Result<PathBuf, ArkError> {
        let joined = self.root_dir.join(vpath.as_str());
        let canonical = fs::canonicalize(&joined).map_err(|_| ArkError::EntryNotFound {
            package: self.metadata.package_id.to_string(),
            path: vpath.as_str().to_owned(),
        })?;
        if !canonical.starts_with(&self.root_dir) || !canonical.is_file() {
            return Err(ArkError::EntryNotFound {
                package: self.metadata.package_id.to_string(),
                path: vpath.as_str().to_owned(),
            });
        }
        Ok(canonical)
    }

    fn guess_mime(path: &str) -> &'static str {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".png") {
            "image/png"
        } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
            "image/jpeg"
        } else if lower.ends_with(".webp") {
            "image/webp"
        } else if lower.ends_with(".svg") {
            "image/svg+xml"
        } else if lower.ends_with(".gif") {
            "image/gif"
        } else if lower.ends_with(".css") {
            "text/css; charset=utf-8"
        } else {
            "application/octet-stream"
        }
    }
}

#[derive(Default)]
struct FrontmatterMeta {
    title: Option<String>,
    license: Option<String>,
    author: Option<String>,
    language: Option<String>,
    tags: Vec<String>,
}

fn normalize_tag_token(raw: &str) -> Option<String> {
    let cleaned = raw
        .trim()
        .trim_start_matches('#')
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '[' | ']' | ',' | ';'));
    if cleaned.len() < 2 || cleaned.len() > 40 {
        return None;
    }
    let mut chars = cleaned.chars();
    let first = chars.next()?;
    if !first.is_alphabetic() {
        return None;
    }
    if !chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/')) {
        return None;
    }
    // Reject 3- or 6-character pure hex color codes like #efebd8 or #fff
    if matches!(cleaned.len(), 3 | 6) && cleaned.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(cleaned.to_lowercase())
}

/// Extracts normalized `#tags` from both YAML frontmatter (`tags: [a, b]`) and inline `#hashtags`,
/// safely ignoring Markdown headings (`# Heading`), fenced code blocks, and inline code spans.
pub fn extract_markdown_tags(raw_markdown: &str) -> Vec<String> {
    let (fm, body) = split_frontmatter(raw_markdown);
    let mut seen = Vec::<String>::new();
    let mut push_unique = |t: String| {
        if !seen.contains(&t) {
            seen.push(t);
        }
    };

    for t in fm.tags {
        push_unique(t);
    }

    let mut in_fence = false;
    for line in body.lines() {
        let trimmed_line = line.trim_start();
        if trimmed_line.starts_with("```") || trimmed_line.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }

        let mut in_inline_code = false;
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0usize;
        while i < chars.len() {
            let ch = chars[i];
            if ch == '`' {
                in_inline_code = !in_inline_code;
                i += 1;
                continue;
            }
            if !in_inline_code && ch == '#' {
                let prev_ok = i == 0
                    || chars[i - 1].is_whitespace()
                    || matches!(chars[i - 1], '(' | '[' | '{' | ',' | ';');
                let next_alpha = i + 1 < chars.len() && chars[i + 1].is_alphabetic();
                if prev_ok && next_alpha {
                    let start = i + 1;
                    let mut end = start;
                    while end < chars.len()
                        && (chars[end].is_alphanumeric() || matches!(chars[end], '_' | '-' | '/'))
                    {
                        end += 1;
                    }
                    let candidate: String = chars[start..end].iter().collect();
                    if let Some(norm) = normalize_tag_token(&candidate) {
                        push_unique(norm);
                    }
                    i = end;
                    continue;
                }
            }
            i += 1;
        }
    }

    seen
}

fn split_frontmatter(raw: &str) -> (FrontmatterMeta, &str) {
    let mut meta = FrontmatterMeta::default();
    let trimmed = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let Some(after_open) = trimmed
        .strip_prefix("---\n")
        .or_else(|| trimmed.strip_prefix("---\r\n"))
    else {
        return (meta, trimmed);
    };

    let Some(end_idx) = after_open.find("\n---") else {
        return (meta, trimmed);
    };
    let yaml_block = &after_open[..end_idx];
    let rest_start = end_idx + 4;
    let body = after_open[rest_start..]
        .strip_prefix("\r\n")
        .or_else(|| after_open[rest_start..].strip_prefix('\n'))
        .unwrap_or(&after_open[rest_start..]);

    for line in yaml_block.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().trim_matches('"').trim_matches('\'').to_owned();
            if val.is_empty() {
                continue;
            }
            match key.as_str() {
                "title" => meta.title = Some(val),
                "license" => meta.license = Some(val),
                "author" | "creator" => meta.author = Some(val),
                "lang" | "language" => meta.language = Some(val),
                "tags" | "tag" => {
                    for part in val.trim_matches(|c| c == '[' || c == ']').split([',', ' ']) {
                        if let Some(t) = normalize_tag_token(part)
                            && !meta.tags.contains(&t)
                        {
                            meta.tags.push(t);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    (meta, body)
}

/// Converts Obsidian-style `[[Target]]` and `[[Target|Display]]` links into standard Markdown links
/// tagged with `ark-wiki:` so `sanitize_and_rewrite_html` captures them as `LinkKind::WikiConcept`.
fn expand_wikilinks(markdown_body: &str) -> String {
    let mut out = String::with_capacity(markdown_body.len());
    let mut rest = markdown_body;

    while let Some(open) = rest.find("[[") {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 2..];
        if let Some(close) = after_open.find("]]") {
            let inner = &after_open[..close];
            if !inner.is_empty() && !inner.contains('\n') {
                let (target, label) = match inner.split_once('|') {
                    Some((t, l)) => (t.trim(), l.trim()),
                    None => (inner.trim(), inner.trim()),
                };
                out.push('[');
                out.push_str(label);
                out.push_str("](ark-wiki:");
                out.push_str(&target.replace(' ', "_"));
                out.push(')');
                rest = &after_open[close + 2..];
                continue;
            }
        }
        out.push_str("[[");
        rest = after_open;
    }
    out.push_str(rest);
    out
}

impl PackageReader for MarkdownPackageReader {
    fn metadata(&self) -> &PackageMetadata {
        &self.metadata
    }

    fn read_document(&self, entry_path: &str) -> Result<NormalizedDocument, ArkError> {
        let requested = if entry_path.trim().is_empty() {
            self.metadata
                .main_entry_path
                .as_deref()
                .unwrap_or("index.md")
        } else {
            entry_path
        };
        let vpath = VirtualPath::parse(requested)?;
        let file_path =
            self.entries
                .get(vpath.as_str())
                .cloned()
                .ok_or_else(|| ArkError::EntryNotFound {
                    package: self.metadata.package_id.to_string(),
                    path: vpath.as_str().to_owned(),
                })?;

        let meta_len = file_path.metadata()?.len();
        if meta_len > MAX_LOCAL_ASSET_BYTES {
            return Err(ArkError::ReadLimitExceeded {
                requested: usize::try_from(meta_len).unwrap_or(usize::MAX),
                limit: usize::try_from(MAX_LOCAL_ASSET_BYTES).unwrap_or(usize::MAX),
            });
        }

        let raw_md = fs::read_to_string(&file_path)?;
        let tags = extract_markdown_tags(&raw_md);
        let (fm, body) = split_frontmatter(&raw_md);
        let expanded = expand_wikilinks(body);

        let mut opts = Options::empty();
        opts.insert(Options::ENABLE_TABLES);
        opts.insert(Options::ENABLE_STRIKETHROUGH);
        opts.insert(Options::ENABLE_TASKLISTS);
        opts.insert(Options::ENABLE_FOOTNOTES);

        let parser = Parser::new_ext(&expanded, opts);
        let mut rendered_html = String::new();
        html::push_html(&mut rendered_html, parser);

        let sanitized =
            sanitize_and_rewrite_html(&rendered_html, &self.metadata.package_id, vpath.as_str());

        let title = fm
            .title
            .or_else(|| sanitized.outline.first().map(|h| h.text.clone()))
            .unwrap_or_else(|| vpath.as_str().to_owned());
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
            tags,
            provenance: SourceProvenance {
                package_id: self.metadata.package_id.clone(),
                format: PackageFormat::Markdown,
                entry_path: vpath.as_str().to_owned(),
                source_title: self.metadata.title.clone(),
                license: fm.license.or_else(|| self.metadata.license.clone()),
                creator: fm.author.or_else(|| self.metadata.creator.clone()),
                language: fm.language.or_else(|| self.metadata.language.clone()),
            },
        })
    }

    fn read_raw_asset(&self, asset_path: &str) -> Result<RawAsset, ArkError> {
        let vpath = VirtualPath::parse(asset_path)?;
        let confined = self.resolve_confined_file(&vpath)?;
        let len = confined.metadata()?.len();
        if len > MAX_LOCAL_ASSET_BYTES {
            return Err(ArkError::ReadLimitExceeded {
                requested: usize::try_from(len).unwrap_or(usize::MAX),
                limit: usize::try_from(MAX_LOCAL_ASSET_BYTES).unwrap_or(usize::MAX),
            });
        }
        let bytes = fs::read(&confined)?;
        Ok(RawAsset {
            entry_path: vpath.as_str().to_owned(),
            mime_type: Self::guess_mime(vpath.as_str()).to_owned(),
            bytes,
        })
    }

    fn list_entries(&self, offset: u32, limit: u32) -> Result<Vec<EntrySummary>, ArkError> {
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        let take_n = usize::try_from(limit.min(200)).unwrap_or(200);
        let summaries = self
            .entries
            .keys()
            .skip(start)
            .take(take_n)
            .map(|k| EntrySummary {
                entry_path: k.clone(),
                title: k.clone(),
                mime_type: "text/markdown".to_owned(),
                is_redirect: false,
            })
            .collect();
        Ok(summaries)
    }

    fn search_titles_fast(&self, query: &str, limit: usize) -> Result<Vec<EntrySummary>, ArkError> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let mut hits: Vec<EntrySummary> = self
            .entries
            .keys()
            .filter(|k| {
                k.to_lowercase().replace('_', " ").contains(&needle)
                    || k.to_lowercase().contains(&needle)
            })
            .take(limit * 2)
            .map(|k| EntrySummary {
                entry_path: k.clone(),
                title: k
                    .rsplit('/')
                    .next()
                    .unwrap_or(k)
                    .trim_end_matches(".md")
                    .replace(['-', '_'], " "),
                mime_type: "text/markdown".to_owned(),
                is_redirect: false,
            })
            .collect();
        hits.truncate(limit);
        Ok(hits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LinkKind;

    #[test]
    fn renders_markdown_frontmatter_tables_wikilinks_and_blocks_escape() {
        let tmp_dir = std::env::temp_dir().join("ark_md_reader_test");
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(tmp_dir.join("notes/assets")).expect("create test dir");

        let note = "---\ntitle: Solar Power Basics\nlicense: CC-BY-4.0\nlang: en\ntags: [energy, off-grid]\n---\n\
                    # Photovoltaics\n\n\
                    Connects to [[Electrical Resistance|Resistance]] and [Guide](setup.md) #solar #hardware `#ignored_code`.\n\n\
                    ![Cell](assets/cell.png)\n\
                    <script>malicious()</script>\n";
        fs::write(tmp_dir.join("notes/solar.md"), note).expect("write md");
        fs::write(tmp_dir.join("notes/assets/cell.png"), b"PNGDATA").expect("write asset");

        let pkg = PackageId::parse("user.vault").expect("valid id");
        let reader = MarkdownPackageReader::open_path(pkg, &tmp_dir).expect("mount vault");

        let doc = reader
            .read_document("notes/solar.md")
            .expect("read solar note");
        assert_eq!(doc.title, "Solar Power Basics");
        assert_eq!(doc.provenance.license.as_deref(), Some("CC-BY-4.0"));
        assert_eq!(doc.tags, vec!["energy", "off-grid", "solar", "hardware"]);
        assert!(!doc.safe_html.contains("<script"));
        assert!(
            doc.safe_html
                .contains("http://ark.localhost/pkg/user.vault/asset/notes/assets/cell.png")
        );
        assert!(
            doc.links
                .iter()
                .any(|l| l.kind == LinkKind::WikiConcept && l.target == "Electrical_Resistance")
        );

        let asset = reader
            .read_raw_asset("notes/assets/cell.png")
            .expect("reads confined asset");
        assert_eq!(asset.bytes, b"PNGDATA");
        assert!(reader.read_raw_asset("../../outside.txt").is_err());

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
