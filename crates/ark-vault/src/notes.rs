use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use ark_formats::extract_markdown_tags;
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
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashedNoteSummary {
    pub trash_id: String,
    pub original_entry_path: String,
    pub title: String,
    pub kind: String,
    pub source_url: Option<String>,
    pub trashed_unix: u64,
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

fn utc_civil_datetime(unix_secs: u64) -> (i32, u32, u32, u32, u32) {
    let days = (unix_secs / 86_400) as i64;
    let rem = unix_secs % 86_400;
    let hour = (rem / 3600) as u32;
    let minute = ((rem % 3600) / 60) as u32;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + i64::from(m <= 2)) as i32;
    (year, m, d, hour, minute)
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
        let tags = extract_markdown_tags(markdown_body);
        let updated_unix = now_unix_secs();

        self.record_vault_entry(
            vpath.as_str(),
            clean_title,
            "note",
            None,
            updated_unix,
            &extracted,
            &tags,
        )?;

        Ok(SavedNoteSummary {
            entry_path: vpath.as_str().to_owned(),
            title: clean_title.to_owned(),
            kind: "note".to_owned(),
            source_url: None,
            updated_unix,
            outgoing_link_count: extracted.len(),
            tags,
        })
    }

    /// Fast 1-click Quick Capture appending a timestamped thought to today's Daily Note
    /// (`notes/daily/YYYY-MM-DD.md`) or saving a standalone Inbox note (`notes/inbox/...`).
    pub fn quick_capture(
        &self,
        destination: &str,
        markdown_text: &str,
        custom_title: Option<&str>,
    ) -> Result<SavedNoteSummary, ArkError> {
        let trimmed_body = markdown_text.trim();
        if trimmed_body.is_empty() {
            return Err(ArkError::InvalidManifest(
                "Quick capture note body cannot be empty".into(),
            ));
        }

        let ts = now_unix_secs();
        let (year, month, day, hour, minute) = utc_civil_datetime(ts);
        let date_slug = format!("{year:04}-{month:02}-{day:02}");
        let time_stamp = format!("{hour:02}:{minute:02} UTC");

        if destination.eq_ignore_ascii_case("daily") {
            let entry_path = format!("notes/daily/{date_slug}.md");
            let title = format!("Daily Log — {date_slug}");
            let combined_body = match self.read_note_markdown(&entry_path) {
                Ok(existing) if !existing.trim().is_empty() => {
                    format!("{existing}\n\n### {time_stamp}\n{trimmed_body}")
                }
                _ => format!("# {title}\n\n#daily\n\n### {time_stamp}\n{trimmed_body}"),
            };
            self.save_note(&format!("daily/{date_slug}"), &title, &combined_body)
        } else {
            let fallback_title = trimmed_body
                .lines()
                .next()
                .unwrap_or("Quick Capture")
                .trim_start_matches('#')
                .trim();
            let chosen_title = custom_title
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(if fallback_title.is_empty() {
                    "Quick Capture"
                } else {
                    fallback_title
                });
            let short_title: String = chosen_title.chars().take(64).collect();
            let rel = format!("inbox/capture-{ts}");
            self.save_note(&rel, &short_title, trimmed_body)
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_vault_entry(
        &self,
        entry_path: &str,
        title: &str,
        kind: &str,
        source_url: Option<&str>,
        updated_unix: u64,
        links: &[(String, String)],
        tags: &[String],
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

        tx.execute(
            "DELETE FROM vault_tags WHERE entry_path = ?1",
            params![entry_path],
        )
        .map_err(|e| ArkError::CatalogFailure(format!("clear vault_tags failed: {e}")))?;

        for tag in tags {
            tx.execute(
                "INSERT OR IGNORE INTO vault_tags (entry_path, tag) VALUES (?1, ?2)",
                params![entry_path, tag],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("insert vault_tag failed: {e}")))?;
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
                    tags: Vec::new(),
                })
            })
            .map_err(|e| ArkError::CatalogFailure(format!("list_notes query failed: {e}")))?;

        let mut list: Vec<SavedNoteSummary> = rows.filter_map(Result::ok).collect();
        if let Ok(mut tag_stmt) =
            guard.prepare("SELECT entry_path, tag FROM vault_tags ORDER BY tag ASC")
            && let Ok(tag_rows) =
                tag_stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        {
            let mut tag_map = std::collections::HashMap::<String, Vec<String>>::new();
            for (ep, tg) in tag_rows.flatten() {
                tag_map.entry(ep).or_default().push(tg);
            }
            for item in &mut list {
                if let Some(tgs) = tag_map.remove(&item.entry_path) {
                    item.tags = tgs;
                }
            }
        }
        Ok(list)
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

    /// Moves a note or web clip into the Vault Recycle Bin (`.trash/`) so it can be restored later.
    pub fn trash_note(&self, entry_path: &str) -> Result<TrashedNoteSummary, ArkError> {
        let vpath = VirtualPath::parse(entry_path.trim().trim_start_matches('/'))?;
        let full_path = self.content_dir.join(vpath.as_str());
        if !full_path.exists() {
            return Err(ArkError::EntryNotFound {
                package: "ark:pkg:user.vault".into(),
                path: vpath.as_str().to_owned(),
            });
        }

        let trashed_unix = now_unix_secs();
        let slug: String = vpath
            .as_str()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let trash_id = format!("{trashed_unix}_{slug}");
        let trash_dir = self.content_dir.join(".trash");
        fs::create_dir_all(&trash_dir)?;
        let trash_file = trash_dir.join(format!("{trash_id}.md"));

        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;

        let (title, kind, source_url): (String, String, Option<String>) = guard
            .query_row(
                "SELECT title, kind, source_url FROM vault_notes WHERE entry_path = ?1",
                params![vpath.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap_or_else(|_| (vpath.as_str().to_owned(), "note".to_owned(), None));

        fs::rename(&full_path, &trash_file)?;
        guard
            .execute(
                "DELETE FROM vault_notes WHERE entry_path = ?1",
                params![vpath.as_str()],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("trash_note delete failed: {e}")))?;
        guard
            .execute(
                "INSERT INTO vault_trash (trash_id, original_entry_path, title, kind, source_url, trashed_unix)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    trash_id,
                    vpath.as_str(),
                    title,
                    kind,
                    source_url,
                    i64::try_from(trashed_unix).unwrap_or(0)
                ],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("trash_note insert failed: {e}")))?;

        Ok(TrashedNoteSummary {
            trash_id,
            original_entry_path: vpath.as_str().to_owned(),
            title,
            kind,
            source_url,
            trashed_unix,
        })
    }

    pub fn list_trashed_notes(&self) -> Result<Vec<TrashedNoteSummary>, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;
        let mut stmt = guard
            .prepare(
                "SELECT trash_id, original_entry_path, title, kind, source_url, trashed_unix
                 FROM vault_trash
                 ORDER BY trashed_unix DESC",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("list_trashed prepare failed: {e}")))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(TrashedNoteSummary {
                    trash_id: r.get(0)?,
                    original_entry_path: r.get(1)?,
                    title: r.get(2)?,
                    kind: r.get(3)?,
                    source_url: r.get(4)?,
                    trashed_unix: u64::try_from(r.get::<_, i64>(5)?).unwrap_or(0),
                })
            })
            .map_err(|e| ArkError::CatalogFailure(format!("list_trashed query failed: {e}")))?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn restore_trashed_note(&self, trash_id: &str) -> Result<SavedNoteSummary, ArkError> {
        let safe_id: String = trash_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let trash_file = self
            .content_dir
            .join(".trash")
            .join(format!("{safe_id}.md"));
        if !trash_file.exists() {
            return Err(ArkError::EntryNotFound {
                package: "ark:pkg:user.vault".into(),
                path: format!(".trash/{safe_id}.md"),
            });
        }

        let item: TrashedNoteSummary = {
            let guard = self
                .conn
                .lock()
                .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;
            guard
                .query_row(
                    "SELECT trash_id, original_entry_path, title, kind, source_url, trashed_unix
                     FROM vault_trash WHERE trash_id = ?1",
                    params![safe_id],
                    |r| {
                        Ok(TrashedNoteSummary {
                            trash_id: r.get(0)?,
                            original_entry_path: r.get(1)?,
                            title: r.get(2)?,
                            kind: r.get(3)?,
                            source_url: r.get(4)?,
                            trashed_unix: u64::try_from(r.get::<_, i64>(5)?).unwrap_or(0),
                        })
                    },
                )
                .map_err(|_| ArkError::EntryNotFound {
                    package: "ark:pkg:user.vault".into(),
                    path: safe_id.clone(),
                })?
        };

        let vpath = VirtualPath::parse(&item.original_entry_path)?;
        let dst = self.content_dir.join(vpath.as_str());
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(&trash_file, &dst)?;

        let raw = fs::read_to_string(&dst).unwrap_or_default();
        let links = extract_markdown_links(&raw);
        let tags = extract_markdown_tags(&raw);
        let updated_unix = now_unix_secs();
        self.record_vault_entry(
            vpath.as_str(),
            &item.title,
            &item.kind,
            item.source_url.as_deref(),
            updated_unix,
            &links,
            &tags,
        )?;

        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;
        let _ = guard.execute(
            "DELETE FROM vault_trash WHERE trash_id = ?1",
            params![safe_id],
        );

        Ok(SavedNoteSummary {
            entry_path: vpath.as_str().to_owned(),
            title: item.title,
            kind: item.kind,
            source_url: item.source_url,
            updated_unix,
            outgoing_link_count: links.len(),
            tags,
        })
    }

    pub fn purge_trashed_note(&self, trash_id: &str) -> Result<(), ArkError> {
        let safe_id: String = trash_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let trash_file = self
            .content_dir
            .join(".trash")
            .join(format!("{safe_id}.md"));
        if trash_file.exists() {
            let _ = fs::remove_file(&trash_file);
        }
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;
        guard
            .execute(
                "DELETE FROM vault_trash WHERE trash_id = ?1",
                params![safe_id],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("purge_trashed_note failed: {e}")))?;
        Ok(())
    }

    pub fn empty_trash(&self) -> Result<usize, ArkError> {
        let trash_dir = self.content_dir.join(".trash");
        if trash_dir.exists() {
            let _ = fs::remove_dir_all(&trash_dir);
            fs::create_dir_all(&trash_dir)?;
        }
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;
        let deleted = guard
            .execute("DELETE FROM vault_trash", [])
            .map_err(|e| ArkError::CatalogFailure(format!("empty_trash failed: {e}")))?;
        Ok(deleted)
    }

    /// Permanently deletes a note directly (bypassing Recycle Bin).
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

    fn normalize_folder_rel(folder_rel_path: &str) -> Result<String, ArkError> {
        let cleaned = folder_rel_path
            .trim()
            .replace('\\', "/")
            .trim_matches('/')
            .to_owned();
        let without_prefix = cleaned
            .strip_prefix("notes/")
            .unwrap_or(&cleaned)
            .trim_matches('/');
        if without_prefix.is_empty() {
            return Err(ArkError::InvalidManifest(
                "folder path must not be empty".into(),
            ));
        }
        let vpath = VirtualPath::parse(&format!("notes/{without_prefix}"))?;
        Ok(vpath
            .as_str()
            .strip_prefix("notes/")
            .unwrap_or(without_prefix)
            .to_owned())
    }

    /// Creates a nested folder inside `notes/` (e.g. `projects/hardware/esp32`).
    pub fn create_folder(&self, folder_rel_path: &str) -> Result<String, ArkError> {
        let rel = Self::normalize_folder_rel(folder_rel_path)?;
        let target = self.content_dir.join("notes").join(&rel);
        fs::create_dir_all(&target)?;
        Ok(rel)
    }

    /// Recursively lists all folders inside `notes/` as sorted forward-slash relative paths.
    pub fn list_folders(&self) -> Result<Vec<String>, ArkError> {
        fn walk_dirs(root: &std::path::Path, current: &std::path::Path, out: &mut Vec<String>) {
            let Ok(entries) = fs::read_dir(current) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir()
                    && let Ok(rel) = path.strip_prefix(root)
                {
                    let rel_str = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("/");
                    if !rel_str.is_empty() && !rel_str.starts_with('.') {
                        out.push(rel_str);
                        walk_dirs(root, &path, out);
                    }
                }
            }
        }

        let notes_root = self.content_dir.join("notes");
        fs::create_dir_all(&notes_root)?;
        let mut folders = Vec::new();
        walk_dirs(&notes_root, &notes_root, &mut folders);
        folders.sort();
        folders.dedup();
        Ok(folders)
    }

    /// Moves/renames a note safely across nested folders while preserving SQLite links and metadata.
    pub fn move_note(
        &self,
        from_entry_path: &str,
        to_rel_path: &str,
    ) -> Result<SavedNoteSummary, ArkError> {
        let src_vpath = VirtualPath::parse(from_entry_path.trim().trim_start_matches('/'))?;
        let src_full = self.content_dir.join(src_vpath.as_str());
        if !src_full.exists() {
            return Err(ArkError::EntryNotFound {
                package: "ark:pkg:user.vault".into(),
                path: src_vpath.as_str().to_owned(),
            });
        }

        let trimmed = to_rel_path
            .trim()
            .replace('\\', "/")
            .trim_start_matches('/')
            .to_owned();
        let prefixed = if trimmed.starts_with("notes/") {
            trimmed
        } else {
            format!("notes/{trimmed}")
        };
        let with_ext = if prefixed.to_ascii_lowercase().ends_with(".md") {
            prefixed
        } else {
            format!("{prefixed}.md")
        };
        let dst_vpath = VirtualPath::parse(&with_ext)?;
        if src_vpath.as_str() == dst_vpath.as_str() {
            let guard = self
                .conn
                .lock()
                .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;
            let (title, kind, source_url, updated_unix): (String, String, Option<String>, i64) =
                guard
                    .query_row(
                        "SELECT title, kind, source_url, updated_unix FROM vault_notes WHERE entry_path = ?1",
                        params![src_vpath.as_str()],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .map_err(|_| ArkError::EntryNotFound {
                        package: "ark:pkg:user.vault".into(),
                        path: src_vpath.as_str().to_owned(),
                    })?;
            return Ok(SavedNoteSummary {
                entry_path: src_vpath.as_str().to_owned(),
                title,
                kind,
                source_url,
                updated_unix: u64::try_from(updated_unix).unwrap_or(0),
                outgoing_link_count: 0,
                tags: Vec::new(),
            });
        }

        let dst_full = self.content_dir.join(dst_vpath.as_str());
        if let Some(parent) = dst_full.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(&src_full, &dst_full)?;

        let (title, kind, source_url): (String, String, Option<String>) = {
            let guard = self
                .conn
                .lock()
                .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;
            let meta = guard
                .query_row(
                    "SELECT title, kind, source_url FROM vault_notes WHERE entry_path = ?1",
                    params![src_vpath.as_str()],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap_or_else(|_| (dst_vpath.as_str().to_owned(), "note".to_owned(), None));
            let _ = guard.execute(
                "DELETE FROM vault_notes WHERE entry_path = ?1",
                params![src_vpath.as_str()],
            );
            meta
        };

        let raw = fs::read_to_string(&dst_full).unwrap_or_default();
        let links = extract_markdown_links(&raw);
        let tags = extract_markdown_tags(&raw);
        let updated_unix = now_unix_secs();
        self.record_vault_entry(
            dst_vpath.as_str(),
            &title,
            &kind,
            source_url.as_deref(),
            updated_unix,
            &links,
            &tags,
        )?;

        Ok(SavedNoteSummary {
            entry_path: dst_vpath.as_str().to_owned(),
            title,
            kind,
            source_url,
            updated_unix,
            outgoing_link_count: links.len(),
            tags,
        })
    }

    /// Safely deletes a nested folder under `notes/` by moving every contained note into Trash first.
    pub fn delete_folder(&self, folder_rel_path: &str) -> Result<usize, ArkError> {
        let rel = Self::normalize_folder_rel(folder_rel_path)?;
        let prefix = format!("notes/{rel}/");
        let notes_in_folder: Vec<String> = self
            .list_notes()?
            .into_iter()
            .filter(|n| n.entry_path.starts_with(&prefix))
            .map(|n| n.entry_path)
            .collect();

        let mut trashed_count = 0usize;
        for entry_path in notes_in_folder {
            if self.trash_note(&entry_path).is_ok() {
                trashed_count += 1;
            }
        }

        let target = self.content_dir.join("notes").join(&rel);
        if target.exists() {
            fs::remove_dir_all(&target)?;
        }
        Ok(trashed_count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manages_nested_folders_moves_notes_and_trashes_folder_safely() {
        let tmp = std::env::temp_dir().join(format!(
            "ark_vault_nested_{}",
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(1)
        ));
        let vault = PersonalVault::open(&tmp).expect("open vault");

        let created = vault
            .create_folder("projects/hardware/esp32")
            .expect("create nested folder");
        assert_eq!(created, "projects/hardware/esp32");

        let note = vault
            .save_note("drafts/pinout", "ESP32 Pinout", "Links to [[Power]].")
            .expect("save note");
        let moved = vault
            .move_note(&note.entry_path, "projects/hardware/esp32/pinout")
            .expect("move note into nested folder");
        assert_eq!(moved.entry_path, "notes/projects/hardware/esp32/pinout.md");

        let folders = vault.list_folders().expect("list folders");
        assert!(folders.contains(&"projects".to_owned()));
        assert!(folders.contains(&"projects/hardware".to_owned()));
        assert!(folders.contains(&"projects/hardware/esp32".to_owned()));

        let trashed_count = vault.delete_folder("projects").expect("delete folder");
        assert_eq!(trashed_count, 1);
        assert!(vault.list_notes().expect("list notes").is_empty());
        assert_eq!(vault.list_trashed_notes().expect("list trash").len(), 1);

        let _ = fs::remove_dir_all(&tmp);
    }
}
