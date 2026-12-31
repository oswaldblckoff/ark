use std::fs;
use std::io::Read;
use std::time::Duration;

use ark_formats::sanitize_and_rewrite_html;
use ark_types::ArkError;
use serde::{Deserialize, Serialize};

use crate::PersonalVault;
use crate::notes::now_unix_secs;

const MAX_WEB_CLIP_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClippedArticle {
    pub entry_path: String,
    pub title: String,
    pub source_url: String,
    pub word_count: usize,
    pub clipped_unix: u64,
}

fn extract_html_title(raw_html: &str) -> Option<String> {
    let lower = raw_html.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let after_tag = &raw_html[start..];
    let gt = after_tag.find('>')?;
    let rest = &after_tag[gt + 1..];
    let end = rest.to_ascii_lowercase().find("</title>")?;
    let title = rest[..end].split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() { None } else { Some(title) }
}

/// Strips page chrome (`<nav>`, `<header>`, `<footer>`, `<aside>`, `<style>`) before running
/// ARK's strict HTML sanitizer to isolate readable article content for offline archiving.
fn strip_layout_clutter(raw_html: &str) -> String {
    let mut cleaned = raw_html.to_owned();
    for clutter_tag in ["nav", "footer", "aside", "style", "noscript", "svg"] {
        let open_pat = format!("<{clutter_tag}");
        let close_pat = format!("</{clutter_tag}>");
        loop {
            let lower = cleaned.to_ascii_lowercase();
            let Some(start) = lower.find(&open_pat) else {
                break;
            };
            let next_b = lower.as_bytes().get(start + open_pat.len()).copied();
            if !matches!(next_b, Some(b' ' | b'>' | b'\t' | b'\r' | b'\n')) {
                break;
            }
            if let Some(rel_end) = lower[start..].find(&close_pat) {
                let end = start + rel_end + close_pat.len();
                cleaned.replace_range(start..end, " ");
            } else {
                break;
            }
        }
    }
    cleaned
}

fn slugify_for_filename(title: &str, unix_ts: u64) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 48 {
            break;
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        format!("clip-{unix_ts}")
    } else {
        format!("{trimmed}-{unix_ts}")
    }
}

fn html_blocks_to_readable_markdown(safe_html: &str) -> String {
    let mut text = safe_html.to_owned();
    for (tag, prefix) in [
        ("</h1>", "\n\n"),
        ("</h2>", "\n\n"),
        ("</h3>", "\n\n"),
        ("</p>", "\n\n"),
        ("</li>", "\n"),
        ("<br>", "\n"),
        ("<br />", "\n"),
    ] {
        text = text.replace(tag, prefix);
    }
    for (h_open, md_prefix) in [
        ("<h1", "\n# "),
        ("<h2", "\n## "),
        ("<h3", "\n### "),
        ("<li", "- "),
    ] {
        while let Some(idx) = text.find(h_open) {
            if let Some(gt) = text[idx..].find('>') {
                text.replace_range(idx..idx + gt + 1, md_prefix);
            } else {
                break;
            }
        }
    }

    let mut plain = String::with_capacity(text.len());
    let mut in_tag = false;
    for ch in text.chars() {
        if ch == '<' {
            in_tag = true;
        } else if ch == '>' {
            in_tag = false;
        } else if !in_tag {
            plain.push(ch);
        }
    }

    plain
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

impl PersonalVault {
    /// Downloads a web page over HTTP(S), cleans advertisements/scripts/navigation clutter,
    /// and saves a permanent offline Markdown snapshot in `clips/` with full URL provenance.
    pub fn clip_from_url(&self, url: &str) -> Result<ClippedArticle, ArkError> {
        let trimmed = url.trim();
        if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
            return Err(ArkError::InvalidManifest(
                "Web Clipper requires an http:// or https:// URL".into(),
            ));
        }

        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_global(Some(Duration::from_secs(25)))
            .build();
        let agent: ureq::Agent = config.into();
        let mut resp = agent
            .get(trimmed)
            .call()
            .map_err(|e| ArkError::TransferFailure(format!("web clip fetch failed: {e}")))?;

        let mut raw_bytes = Vec::new();
        resp.body_mut()
            .as_reader()
            .take((MAX_WEB_CLIP_BYTES + 1) as u64)
            .read_to_end(&mut raw_bytes)
            .map_err(|e| ArkError::TransferFailure(format!("web clip read failed: {e}")))?;

        if raw_bytes.len() > MAX_WEB_CLIP_BYTES {
            return Err(ArkError::ReadLimitExceeded {
                requested: raw_bytes.len(),
                limit: MAX_WEB_CLIP_BYTES,
            });
        }

        let html = String::from_utf8_lossy(&raw_bytes);
        self.clip_raw_html(trimmed, &html, None)
    }

    /// Sanitizes and archives raw HTML (from `clip_from_url`, browser extension, or clipboard)
    /// into the local offline Vault.
    pub fn clip_raw_html(
        &self,
        source_url: &str,
        raw_html: &str,
        title_override: Option<&str>,
    ) -> Result<ClippedArticle, ArkError> {
        let pkg_id = Self::package_id()?;
        let clipped_unix = now_unix_secs();

        let extracted_title = title_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| extract_html_title(raw_html));

        let decluttered = strip_layout_clutter(raw_html);
        let sanitized = sanitize_and_rewrite_html(&decluttered, &pkg_id, "clips/article.html");

        let title = extracted_title
            .or_else(|| sanitized.outline.first().map(|h| h.text.clone()))
            .unwrap_or_else(|| source_url.to_owned());

        let slug = slugify_for_filename(&title, clipped_unix);
        let entry_path = format!("clips/{slug}.md");
        let full_path = self.content_dir.join(&entry_path);

        let body_md = html_blocks_to_readable_markdown(&sanitized.safe_html);
        let word_count = body_md.split_whitespace().count();
        let safe_title = title.replace('"', "'");
        let safe_url = source_url.replace('"', "%22");

        let file_content = format!(
            "---\ntitle: \"{safe_title}\"\nsource_url: \"{safe_url}\"\n---\n\n> Clipped offline from: {source_url}\n\n{body_md}\n"
        );

        let tmp = full_path.with_extension("md.tmp");
        fs::write(&tmp, file_content)?;
        fs::rename(&tmp, &full_path)?;

        self.record_vault_entry(
            &entry_path,
            &title,
            "webclip",
            Some(source_url),
            clipped_unix,
            &[],
            &["webclip".to_owned()],
        )?;

        Ok(ClippedArticle {
            entry_path,
            title,
            source_url: source_url.to_owned(),
            word_count,
            clipped_unix,
        })
    }
}

#[cfg(test)]
mod tests {
    use ark_formats::{MarkdownPackageReader, PackageReader};
    use ark_types::PackageId;

    use crate::{AnnotationKind, PersonalVault};

    #[test]
    fn saves_notes_tracks_backlinks_clips_html_and_stores_annotations() {
        let tmp = std::env::temp_dir().join("ark_vault_m4_test");
        let _ = std::fs::remove_dir_all(&tmp);

        let vault = PersonalVault::open(&tmp).expect("open vault");
        let saved = vault
            .save_note(
                "engineering/solar-rig",
                "Off-Grid Solar Rig",
                "Requires [[Water Filtration]] pump and [[Battery Bank|LiFePO4 Cells]].",
            )
            .expect("save note");
        assert_eq!(saved.outgoing_link_count, 2);

        let backlinks = vault
            .backlinks_for("Water Filtration")
            .expect("query backlinks");
        assert_eq!(backlinks.len(), 1);
        assert_eq!(backlinks[0].source_title, "Off-Grid Solar Rig");

        let clipped = vault
            .clip_raw_html(
                "https://example.org/desalination",
                "<html><head><title>Solar Desalination Guide</title></head><body><nav>Menu</nav><script>ads()</script><h1>Distillation</h1><p>Evaporation separates pure water from dissolved salts.</p><footer>Copyright</footer></body></html>",
                None,
            )
            .expect("clip raw html");
        assert_eq!(clipped.title, "Solar Desalination Guide");
        assert!(clipped.word_count >= 7);

        // Verify both note and clipped article are immediately readable via MarkdownPackageReader!
        let reader = MarkdownPackageReader::open_path(
            PersonalVault::package_id().expect("id"),
            vault.content_dir(),
        )
        .expect("mount vault content");
        let clip_doc = reader
            .read_document(&clipped.entry_path)
            .expect("read clipped markdown");
        assert!(
            clip_doc
                .safe_html
                .contains("Evaporation separates pure water")
        );
        assert!(!clip_doc.safe_html.contains("ads()"));
        assert!(!clip_doc.safe_html.contains("Menu"));

        // Verify cross-package annotations on an external Wikipedia ZIM document
        let wiki_pkg = PackageId::parse("kiwix.wikipedia.en").expect("id");
        let ann = vault
            .add_annotation(
                &wiki_pkg,
                "A/Photovoltaics",
                AnnotationKind::Highlight,
                Some("Silicon cells reach 22% efficiency"),
                Some("Compare with my roof panels"),
            )
            .expect("add annotation");
        let listed = vault
            .list_annotations_for_document(&wiki_pkg, "A/Photovoltaics")
            .expect("list annotations");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].annotation_id, ann.annotation_id);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
