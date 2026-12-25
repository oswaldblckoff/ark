use std::fmt;
use std::path::Path;
use std::sync::Mutex;

use ark_formats::{NormalizedDocument, PackageFormat, PackageMetadata};
use ark_types::{ArkError, DocumentId, PackageId};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::manifest::IndexBuildState;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogDocumentRecord {
    pub document_id: DocumentId,
    pub package_id: PackageId,
    pub entry_path: String,
    pub title: String,
    pub language: String,
    pub heading_count: u32,
    pub link_count: u32,
}

/// SQLite-backed Global Metadata Catalog (configured with WAL for fast concurrent reads).
pub struct GlobalCatalog {
    conn: Mutex<Connection>,
}

impl fmt::Debug for GlobalCatalog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GlobalCatalog").finish()
    }
}

impl GlobalCatalog {
    pub fn open_in_memory() -> Result<Self, ArkError> {
        let conn = Connection::open_in_memory()
            .map_err(|e| ArkError::CatalogFailure(format!("sqlite in-memory open failed: {e}")))?;
        let catalog = Self {
            conn: Mutex::new(conn),
        };
        catalog.init_schema()?;
        Ok(catalog)
    }

    pub fn open_file(db_path: impl AsRef<Path>) -> Result<Self, ArkError> {
        if let Some(parent) = db_path.as_ref().parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path.as_ref())
            .map_err(|e| ArkError::CatalogFailure(format!("sqlite file open failed: {e}")))?;
        let catalog = Self {
            conn: Mutex::new(conn),
        };
        catalog.init_schema()?;
        Ok(catalog)
    }

    fn init_schema(&self) -> Result<(), ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("catalog mutex poisoned".into()))?;
        guard
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = NORMAL;
                 PRAGMA foreign_keys = ON;

                 CREATE TABLE IF NOT EXISTS packages (
                     package_id TEXT PRIMARY KEY,
                     title TEXT NOT NULL,
                     format TEXT NOT NULL,
                     language TEXT,
                     license TEXT,
                     entry_count INTEGER NOT NULL,
                     archive_bytes INTEGER NOT NULL,
                     index_state TEXT NOT NULL
                 );

                 CREATE TABLE IF NOT EXISTS documents (
                     document_id TEXT PRIMARY KEY,
                     package_id TEXT NOT NULL REFERENCES packages(package_id) ON DELETE CASCADE,
                     entry_path TEXT NOT NULL,
                     title TEXT NOT NULL,
                     title_lower TEXT NOT NULL,
                     language TEXT NOT NULL,
                     heading_count INTEGER NOT NULL,
                     link_count INTEGER NOT NULL
                 );

                 CREATE INDEX IF NOT EXISTS idx_documents_pkg ON documents(package_id);
                 CREATE INDEX IF NOT EXISTS idx_documents_title_lower ON documents(title_lower);
                 CREATE INDEX IF NOT EXISTS idx_documents_lang ON documents(language);",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("schema migration failed: {e}")))?;
        Ok(())
    }

    pub fn upsert_package(
        &self,
        meta: &PackageMetadata,
        state: IndexBuildState,
    ) -> Result<(), ArkError> {
        let format_str = match meta.format {
            PackageFormat::Zim => "zim",
            PackageFormat::Markdown => "markdown",
        };
        let state_str = match state {
            IndexBuildState::Queued => "queued",
            IndexBuildState::Building => "building",
            IndexBuildState::Paused => "paused",
            IndexBuildState::Ready => "ready",
        };

        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("catalog mutex poisoned".into()))?;
        guard
            .execute(
                "INSERT INTO packages (
                    package_id, title, format, language, license, entry_count, archive_bytes, index_state
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(package_id) DO UPDATE SET
                    title = excluded.title,
                    format = excluded.format,
                    language = excluded.language,
                    license = excluded.license,
                    entry_count = excluded.entry_count,
                    archive_bytes = excluded.archive_bytes,
                    index_state = excluded.index_state",
                params![
                    meta.package_id.as_str(),
                    meta.title,
                    format_str,
                    meta.language,
                    meta.license,
                    meta.entry_count,
                    i64::try_from(meta.archive_bytes).unwrap_or(i64::MAX),
                    state_str,
                ],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("upsert_package failed: {e}")))?;
        Ok(())
    }

    pub fn upsert_documents_batch(&self, docs: &[NormalizedDocument]) -> Result<(), ArkError> {
        if docs.is_empty() {
            return Ok(());
        }
        let mut guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("catalog mutex poisoned".into()))?;
        let tx = guard
            .transaction()
            .map_err(|e| ArkError::CatalogFailure(format!("begin tx failed: {e}")))?;

        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO documents (
                        document_id, package_id, entry_path, title, title_lower, language, heading_count, link_count
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT(document_id) DO UPDATE SET
                        entry_path = excluded.entry_path,
                        title = excluded.title,
                        title_lower = excluded.title_lower,
                        language = excluded.language,
                        heading_count = excluded.heading_count,
                        link_count = excluded.link_count",
                )
                .map_err(|e| ArkError::CatalogFailure(format!("prepare upsert failed: {e}")))?;

            for doc in docs {
                let lang = doc
                    .provenance
                    .language
                    .as_deref()
                    .unwrap_or("und")
                    .to_ascii_lowercase();
                let title_lower = doc.title.trim().to_lowercase();
                stmt.execute(params![
                    doc.document_id.as_str(),
                    doc.package_id.as_str(),
                    doc.entry_path,
                    doc.title,
                    title_lower,
                    lang,
                    u32::try_from(doc.outline.len()).unwrap_or(u32::MAX),
                    u32::try_from(doc.links.len()).unwrap_or(u32::MAX),
                ])
                .map_err(|e| ArkError::CatalogFailure(format!("upsert document failed: {e}")))?;
            }
        }

        tx.commit()
            .map_err(|e| ArkError::CatalogFailure(format!("commit tx failed: {e}")))?;
        Ok(())
    }

    /// Removes a single package and cascades deletion to its cataloged document rows in O(1) index time.
    pub fn remove_package(&self, package_id: &PackageId) -> Result<(), ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("catalog mutex poisoned".into()))?;
        guard
            .execute(
                "DELETE FROM packages WHERE package_id = ?1",
                params![package_id.as_str()],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("remove_package failed: {e}")))?;
        Ok(())
    }

    pub fn document_count(&self) -> Result<u64, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("catalog mutex poisoned".into()))?;
        let count: i64 = guard
            .query_row("SELECT COUNT(*) FROM documents", [], |row| row.get(0))
            .map_err(|e| ArkError::CatalogFailure(format!("count query failed: {e}")))?;
        Ok(u64::try_from(count).unwrap_or(0))
    }

    pub fn lookup_title_prefix(
        &self,
        prefix: &str,
        limit: usize,
    ) -> Result<Vec<CatalogDocumentRecord>, ArkError> {
        let clean = prefix.trim().to_lowercase();
        if clean.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let pattern = format!("{clean}%");
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("catalog mutex poisoned".into()))?;
        let mut stmt = guard
            .prepare(
                "SELECT document_id, package_id, entry_path, title, language, heading_count, link_count
                 FROM documents
                 WHERE title_lower LIKE ?1
                 ORDER BY title_lower ASC
                 LIMIT ?2",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("prefix query prepare failed: {e}")))?;

        let rows = stmt
            .query_map(
                params![pattern, i64::try_from(limit.min(100)).unwrap_or(100)],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, u32>(5)?,
                        row.get::<_, u32>(6)?,
                    ))
                },
            )
            .map_err(|e| ArkError::CatalogFailure(format!("prefix query failed: {e}")))?;

        let mut records = Vec::new();
        for item in rows {
            let (doc_s, pkg_s, entry_path, title, language, heading_count, link_count) =
                item.map_err(|e| ArkError::CatalogFailure(format!("row read error: {e}")))?;
            if let (Ok(document_id), Ok(package_id)) =
                (DocumentId::parse(doc_s), PackageId::parse(pkg_s))
            {
                records.push(CatalogDocumentRecord {
                    document_id,
                    package_id,
                    entry_path,
                    title,
                    language,
                    heading_count,
                    link_count,
                });
            }
        }
        Ok(records)
    }
}
