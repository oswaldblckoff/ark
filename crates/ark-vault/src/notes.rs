use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use ark_types::ArkError;
use ark_vfs::VirtualPath;
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::PersonalVault;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedNoteSummary {
    pub entry_path: String,
    pub title: String,
    pub kind: String,
    pub source_url: Option<String>,
    pub updated_unix: u64,
    pub outgoing_link_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BacklinkRecord {
    pub source_entry_path: String,
    pub source_title: String,
    pub link_label: String,
}

pub(crate) fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Extracts `[[Target]]` / `[[Target|Label]]` and standard `[Label](target)` links from Markdown.
pub fn extract_markdown_links(markdown: &str) -> Vec<(String, String)> {
    let mut links = Vec::new();
    let mut rest = markdown;

    while let Some(open) = rest.find("[[") {
        let after = &rest[open + 2..];
        if let Some(close) = after.find("]]") {
            let inner = &after[..close];
            if !inner.is_empty() && !inner.contains('\n') {
                let (target, label) = match inner.split_once('|') {
                    Some((t, l)) => (t.trim(), l.trim()),
                    None => (inner.trim(), inner.trim()),
                };
                if !target.is_empty() {
                    links.push((target.replace(' ', "_"), label.to_owned()));
                }
                rest = &after[close + 2..];
                continue;
            }
        }
        rest = after;
    }
    links
}

impl PersonalVault {
    /// Creates or updates a Markdown note inside `notes/` and updates the SQLite backlink graph.
    pub fn save_note(
        &self,
        note_rel_path: &str,
        title: &str,
        markdown_body: &str,
    ) -> Result<SavedNoteSummary, ArkError> {
        let clean_title = title.trim();
        if clean_title.is_empty() {
            return Err(ArkError::InvalidManifest(
                "note title must not be empty".into(),
            ));
        }

        let trimmed = note_rel_path.trim().trim_start_matches('/');
        let prefixed = if trimmed.starts_with("notes/") {
            trimmed.to_owned()
        } else {
            format!("notes/{trimmed}")
        };
        let with_ext = if prefixed.to_ascii_lowercase().ends_with(".md") {
            prefixed
        } else {
            format!("{prefixed}.md")
        };
        let vpath = VirtualPath::parse(&with_ext)?;

        let full_path = self.content_dir.join(vpath.as_str());
        if let Some(parent) = full_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let escaped_title = clean_title.replace('"', "'");
        let file_contents = format!("---\ntitle: \"{escaped_title}\"\n---\n\n{markdown_body}\n");
        let tmp_path = full_path.with_extension("md.tmp");
        fs::write(&tmp_path, file_contents)?;
        fs::rename(&tmp_path, &full_path)?;

        let extracted = extract_markdown_links(markdown_body);
        let updated_unix = now_unix_secs();

        self.record_vault_entry(
            vpath.as_str(),
            clean_title,
            "note",
            None,
            updated_unix,
            &extracted,
        )?;

        Ok(SavedNoteSummary {
            entry_path: vpath.as_str().to_owned(),
            title: clean_title.to_owned(),
            kind: "note".to_owned(),
            source_url: None,
            updated_unix,
            outgoing_link_count: extracted.len(),
        })
    }

    pub(crate) fn record_vault_entry(
        &self,
        entry_path: &str,
        title: &str,
        kind: &str,
        source_url: Option<&str>,
        updated_unix: u64,
        links: &[(String, String)],
    ) -> Result<(), ArkError> {
        let mut guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;
        let tx = guard
            .transaction()
            .map_err(|e| ArkError::CatalogFailure(format!("vault tx start failed: {e}")))?;

        tx.execute(
            "INSERT INTO vault_notes (entry_path, title, kind, source_url, updated_unix)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(entry_path) DO UPDATE SET
                title = excluded.title,
                kind = excluded.kind,
                source_url = excluded.source_url,
                updated_unix = excluded.updated_unix",
            params![
                entry_path,
                title,
                kind,
                source_url,
                i64::try_from(updated_unix).unwrap_or(0),
            ],
        )
        .map_err(|e| ArkError::CatalogFailure(format!("upsert vault_note failed: {e}")))?;

        tx.execute(
            "DELETE FROM vault_links WHERE source_entry_path = ?1",
            params![entry_path],
        )
        .map_err(|e| ArkError::CatalogFailure(format!("clear vault_links failed: {e}")))?;

        for (target, label) in links {
            let lower = target.to_lowercase();
            tx.execute(
                "INSERT INTO vault_links (source_entry_path, target_ref, target_lower, label)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(source_entry_path, target_ref) DO UPDATE SET label = excluded.label",
                params![entry_path, target, lower, label],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("insert vault_link failed: {e}")))?;
        }

        tx.commit()
            .map_err(|e| ArkError::CatalogFailure(format!("vault tx commit failed: {e}")))?;
        Ok(())
    }

    pub fn list_notes(&self) -> Result<Vec<SavedNoteSummary>, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;
        let mut stmt = guard
            .prepare(
                "SELECT n.entry_path, n.title, n.kind, n.source_url, n.updated_unix,
                        (SELECT COUNT(*) FROM vault_links l WHERE l.source_entry_path = n.entry_path)
                 FROM vault_notes n
                 ORDER BY n.updated_unix DESC, n.entry_path ASC",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("list_notes prepare failed: {e}")))?;

        let rows = stmt
            .query_map([], |row| {
                Ok(SavedNoteSummary {
                    entry_path: row.get(0)?,
                    title: row.get(1)?,
                    kind: row.get(2)?,
                    source_url: row.get(3)?,
                    updated_unix: u64::try_from(row.get::<_, i64>(4)?).unwrap_or(0),
                    outgoing_link_count: usize::try_from(row.get::<_, i64>(5)?).unwrap_or(0),
                })
            })
            .map_err(|e| ArkError::CatalogFailure(format!("list_notes query failed: {e}")))?;

        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Finds every personal note or clipped web article linking to `target_ref`
    /// (such as a concept `[[Water_Filtration]]` or a global package document).
    pub fn backlinks_for(&self, target_ref: &str) -> Result<Vec<BacklinkRecord>, ArkError> {
        let normalized = target_ref.trim().replace(' ', "_").to_lowercase();
        if normalized.is_empty() {
            return Ok(Vec::new());
        }

        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;
        let mut stmt = guard
            .prepare(
                "SELECT l.source_entry_path, n.title, l.label
                 FROM vault_links l
                 JOIN vault_notes n ON n.entry_path = l.source_entry_path
                 WHERE l.target_lower = ?1
                 ORDER BY n.updated_unix DESC",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("backlinks prepare failed: {e}")))?;

        let rows = stmt
            .query_map(params![normalized], |row| {
                Ok(BacklinkRecord {
                    source_entry_path: row.get(0)?,
                    source_title: row.get(1)?,
                    link_label: row.get(2)?,
                })
            })
            .map_err(|e| ArkError::CatalogFailure(format!("backlinks query failed: {e}")))?;

        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Reads the raw Markdown body (stripping YAML frontmatter) for editing in the Vault UI.
    pub fn read_note_markdown(&self, entry_path: &str) -> Result<String, ArkError> {
        let vpath = VirtualPath::parse(entry_path.trim().trim_start_matches('/'))?;
        let full_path = self.content_dir.join(vpath.as_str());
        let raw = fs::read_to_string(&full_path).map_err(|_| ArkError::EntryNotFound {
            package: "ark:pkg:user.vault".into(),
            path: vpath.as_str().to_owned(),
        })?;
        if let Some(after_open) = raw.strip_prefix("---\n")
            && let Some(end_idx) = after_open.find("\n---\n")
        {
            return Ok(after_open[end_idx + 5..].trim().to_owned());
        }
        Ok(raw)
    }

    /// Deletes a note or web clip from disk and removes its metadata & outgoing links from SQLite.
    pub fn delete_note(&self, entry_path: &str) -> Result<(), ArkError> {
        let vpath = VirtualPath::parse(entry_path.trim().trim_start_matches('/'))?;
        let full_path = self.content_dir.join(vpath.as_str());
        if full_path.exists() {
            fs::remove_file(&full_path)?;
        }
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;
        guard
            .execute(
                "DELETE FROM vault_notes WHERE entry_path = ?1",
                params![vpath.as_str()],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("delete_note failed: {e}")))?;
        Ok(())
    }
}
