use ark_types::{ArkError, PackageId};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::PersonalVault;
use crate::notes::now_unix_secs;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationKind {
    Bookmark,
    Highlight,
    MarginNote,
}

impl AnnotationKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Bookmark => "bookmark",
            Self::Highlight => "highlight",
            Self::MarginNote => "margin_note",
        }
    }

    fn from_db(raw: &str) -> Self {
        match raw {
            "highlight" => Self::Highlight,
            "margin_note" => Self::MarginNote,
            _ => Self::Bookmark,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnnotationRecord {
    pub annotation_id: i64,
    pub package_id: PackageId,
    pub entry_path: String,
    pub kind: AnnotationKind,
    pub selected_quote: Option<String>,
    pub note_body: Option<String>,
    pub created_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReadingProgressRecord {
    pub package_id: PackageId,
    pub entry_path: String,
    pub title: String,
    pub scroll_ratio: f64,
    pub heading_anchor: Option<String>,
    pub updated_unix: u64,
}

impl PersonalVault {
    /// Attaches a resilient bookmark, highlight, or margin note to any document in any package
    /// (ZIM encyclopaedia, EPUB chapter, PDF page, or personal note).
    pub fn add_annotation(
        &self,
        package_id: &PackageId,
        entry_path: &str,
        kind: AnnotationKind,
        selected_quote: Option<&str>,
        note_body: Option<&str>,
    ) -> Result<AnnotationRecord, ArkError> {
        let created_unix = now_unix_secs();
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;

        guard
            .execute(
                "INSERT INTO annotations (package_id, entry_path, kind, selected_quote, note_body, created_unix)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    package_id.as_str(),
                    entry_path,
                    kind.as_str(),
                    selected_quote,
                    note_body,
                    i64::try_from(created_unix).unwrap_or(0),
                ],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("add_annotation failed: {e}")))?;

        let annotation_id = guard.last_insert_rowid();
        Ok(AnnotationRecord {
            annotation_id,
            package_id: package_id.clone(),
            entry_path: entry_path.to_owned(),
            kind,
            selected_quote: selected_quote.map(str::to_owned),
            note_body: note_body.map(str::to_owned),
            created_unix,
        })
    }

    pub fn list_annotations_for_document(
        &self,
        package_id: &PackageId,
        entry_path: &str,
    ) -> Result<Vec<AnnotationRecord>, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;
        let mut stmt = guard
            .prepare(
                "SELECT annotation_id, package_id, entry_path, kind, selected_quote, note_body, created_unix
                 FROM annotations
                 WHERE package_id = ?1 AND entry_path = ?2
                 ORDER BY annotation_id ASC",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("prepare annotations failed: {e}")))?;

        let rows = stmt
            .query_map(params![package_id.as_str(), entry_path], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, i64>(6)?,
                ))
            })
            .map_err(|e| ArkError::CatalogFailure(format!("query annotations failed: {e}")))?;

        let mut list = Vec::new();
        for item in rows.flatten() {
            if let Ok(pkg) = PackageId::parse(item.1) {
                list.push(AnnotationRecord {
                    annotation_id: item.0,
                    package_id: pkg,
                    entry_path: item.2,
                    kind: AnnotationKind::from_db(&item.3),
                    selected_quote: item.4,
                    note_body: item.5,
                    created_unix: u64::try_from(item.6).unwrap_or(0),
                });
            }
        }
        Ok(list)
    }

    pub fn remove_annotation(&self, annotation_id: i64) -> Result<(), ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;
        guard
            .execute(
                "DELETE FROM annotations WHERE annotation_id = ?1",
                params![annotation_id],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("remove_annotation failed: {e}")))?;
        Ok(())
    }

    pub fn list_all_annotations(
        &self,
        kind_filter: Option<AnnotationKind>,
        limit: usize,
    ) -> Result<Vec<AnnotationRecord>, ArkError> {
        let lim = i64::try_from(limit.clamp(1, 500)).unwrap_or(100);
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;

        let sql = if kind_filter.is_some() {
            "SELECT annotation_id, package_id, entry_path, kind, selected_quote, note_body, created_unix
             FROM annotations
             WHERE kind = ?1
             ORDER BY annotation_id DESC
             LIMIT ?2"
        } else {
            "SELECT annotation_id, package_id, entry_path, kind, selected_quote, note_body, created_unix
             FROM annotations
             ORDER BY annotation_id DESC
             LIMIT ?1"
        };

        let mut stmt = guard.prepare(sql).map_err(|e| {
            ArkError::CatalogFailure(format!("prepare all annotations failed: {e}"))
        })?;

        type RawAnnotationRow = (
            i64,
            String,
            String,
            String,
            Option<String>,
            Option<String>,
            i64,
        );

        let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<RawAnnotationRow> {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, i64>(6)?,
            ))
        };

        let collected: Vec<RawAnnotationRow> = if let Some(k) = kind_filter {
            stmt.query_map(params![k.as_str(), lim], map_row)
                .map_err(|e| {
                    ArkError::CatalogFailure(format!("query all annotations failed: {e}"))
                })?
                .flatten()
                .collect()
        } else {
            stmt.query_map(params![lim], map_row)
                .map_err(|e| {
                    ArkError::CatalogFailure(format!("query all annotations failed: {e}"))
                })?
                .flatten()
                .collect()
        };

        let mut list = Vec::with_capacity(collected.len());
        for item in collected {
            if let Ok(pkg) = PackageId::parse(item.1) {
                list.push(AnnotationRecord {
                    annotation_id: item.0,
                    package_id: pkg,
                    entry_path: item.2,
                    kind: AnnotationKind::from_db(&item.3),
                    selected_quote: item.4,
                    note_body: item.5,
                    created_unix: u64::try_from(item.6).unwrap_or(0),
                });
            }
        }
        Ok(list)
    }

    pub fn save_reading_progress(
        &self,
        package_id: &PackageId,
        entry_path: &str,
        title: &str,
        scroll_ratio: f64,
        heading_anchor: Option<&str>,
    ) -> Result<ReadingProgressRecord, ArkError> {
        let clamped_ratio = scroll_ratio.clamp(0.0, 1.0);
        let updated_unix = now_unix_secs();
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;

        guard
            .execute(
                "INSERT INTO reading_progress (package_id, entry_path, title, scroll_ratio, heading_anchor, updated_unix)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(package_id, entry_path) DO UPDATE SET
                    title = excluded.title,
                    scroll_ratio = excluded.scroll_ratio,
                    heading_anchor = excluded.heading_anchor,
                    updated_unix = excluded.updated_unix",
                params![
                    package_id.as_str(),
                    entry_path,
                    title.trim(),
                    clamped_ratio,
                    heading_anchor,
                    i64::try_from(updated_unix).unwrap_or(0),
                ],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("save_reading_progress failed: {e}")))?;

        Ok(ReadingProgressRecord {
            package_id: package_id.clone(),
            entry_path: entry_path.to_owned(),
            title: title.trim().to_owned(),
            scroll_ratio: clamped_ratio,
            heading_anchor: heading_anchor.map(str::to_owned),
            updated_unix,
        })
    }

    pub fn get_reading_progress(
        &self,
        package_id: &PackageId,
        entry_path: &str,
    ) -> Result<Option<ReadingProgressRecord>, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;
        let mut stmt = guard
            .prepare(
                "SELECT package_id, entry_path, title, scroll_ratio, heading_anchor, updated_unix
                 FROM reading_progress
                 WHERE package_id = ?1 AND entry_path = ?2
                 LIMIT 1",
            )
            .map_err(|e| {
                ArkError::CatalogFailure(format!("get_reading_progress prepare failed: {e}"))
            })?;

        let mut rows = stmt
            .query_map(params![package_id.as_str(), entry_path], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, f64>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, i64>(5)?,
                ))
            })
            .map_err(|e| {
                ArkError::CatalogFailure(format!("get_reading_progress query failed: {e}"))
            })?;

        if let Some(Ok(item)) = rows.next()
            && let Ok(pkg) = PackageId::parse(item.0)
        {
            return Ok(Some(ReadingProgressRecord {
                package_id: pkg,
                entry_path: item.1,
                title: item.2,
                scroll_ratio: item.3,
                heading_anchor: item.4,
                updated_unix: u64::try_from(item.5).unwrap_or(0),
            }));
        }
        Ok(None)
    }

    pub fn list_recent_reading_progress(
        &self,
        limit: usize,
    ) -> Result<Vec<ReadingProgressRecord>, ArkError> {
        let lim = i64::try_from(limit.clamp(1, 50)).unwrap_or(10);
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;
        let mut stmt = guard
            .prepare(
                "SELECT package_id, entry_path, title, scroll_ratio, heading_anchor, updated_unix
                 FROM reading_progress
                 ORDER BY updated_unix DESC
                 LIMIT ?1",
            )
            .map_err(|e| {
                ArkError::CatalogFailure(format!("list_reading_progress prepare failed: {e}"))
            })?;

        let rows = stmt
            .query_map(params![lim], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, f64>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, i64>(5)?,
                ))
            })
            .map_err(|e| {
                ArkError::CatalogFailure(format!("list_reading_progress query failed: {e}"))
            })?;

        let mut list = Vec::new();
        for item in rows.flatten() {
            if let Ok(pkg) = PackageId::parse(item.0) {
                list.push(ReadingProgressRecord {
                    package_id: pkg,
                    entry_path: item.1,
                    title: item.2,
                    scroll_ratio: item.3,
                    heading_anchor: item.4,
                    updated_unix: u64::try_from(item.5).unwrap_or(0),
                });
            }
        }
        Ok(list)
    }
}
