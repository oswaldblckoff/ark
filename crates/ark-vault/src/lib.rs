pub mod annotations;
pub mod clipper;
pub mod notes;

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ark_types::{ArkError, PackageId, VAULT_SQLITE_SCHEMA_VERSION};
use rusqlite::Connection;

pub use annotations::{AnnotationKind, AnnotationRecord, ReadingProgressRecord};
pub use clipper::ClippedArticle;
pub use notes::{BacklinkRecord, SavedNoteSummary, TrashedNoteSummary};

pub const USER_VAULT_PACKAGE_ID: &str = "ark:pkg:user.vault";

/// Manages the user's Personal Markdown Vault, bidirectional `[[WikiLink]]` backlinks,
/// resilient cross-package document annotations/bookmarks, and offline Web Clipper saves.
pub struct PersonalVault {
    content_dir: PathBuf,
    conn: Mutex<Connection>,
}

impl fmt::Debug for PersonalVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PersonalVault")
            .field("content_dir", &self.content_dir)
            .finish()
    }
}

impl PersonalVault {
    pub fn open(data_root: impl AsRef<Path>) -> Result<Self, ArkError> {
        let vault_root = data_root.as_ref().join("vault");
        let content_dir = vault_root.join("content");
        fs::create_dir_all(content_dir.join("notes"))?;
        fs::create_dir_all(content_dir.join("clips"))?;
        fs::create_dir_all(content_dir.join(".trash"))?;

        let db_path = vault_root.join("vault.sqlite");
        let conn = Connection::open(db_path)
            .map_err(|e| ArkError::CatalogFailure(format!("vault sqlite open failed: {e}")))?;

        let vault = Self {
            content_dir,
            conn: Mutex::new(conn),
        };
        vault.init_schema()?;
        Ok(vault)
    }

    pub fn package_id() -> Result<PackageId, ArkError> {
        PackageId::parse(USER_VAULT_PACKAGE_ID)
    }

    pub fn content_dir(&self) -> &Path {
        &self.content_dir
    }

    /// Flushes any pending SQLite WAL frames into `vault.sqlite` before portable bundle export.
    pub fn flush_wal(&self) -> Result<(), ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;

        let existing_ver: u32 = guard
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap_or(0);
        if existing_ver > VAULT_SQLITE_SCHEMA_VERSION {
            return Err(ArkError::CatalogFailure(format!(
                "Personal Vault database uses schema v{existing_ver}, which requires a newer version of ARK (current engine supports up to v{VAULT_SQLITE_SCHEMA_VERSION})."
            )));
        }

        guard
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|e| ArkError::CatalogFailure(format!("vault wal checkpoint failed: {e}")))
    }

    fn init_schema(&self) -> Result<(), ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("vault sqlite mutex poisoned".into()))?;

        let existing_ver: u32 = guard
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap_or(0);
        if existing_ver > VAULT_SQLITE_SCHEMA_VERSION {
            return Err(ArkError::CatalogFailure(format!(
                "Personal Vault database uses schema v{existing_ver}, which requires a newer version of ARK (current engine supports up to v{VAULT_SQLITE_SCHEMA_VERSION})."
            )));
        }

        guard
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = NORMAL;
                 PRAGMA foreign_keys = ON;

                 CREATE TABLE IF NOT EXISTS vault_notes (
                     entry_path TEXT PRIMARY KEY,
                     title TEXT NOT NULL,
                     kind TEXT NOT NULL,
                     source_url TEXT,
                     updated_unix INTEGER NOT NULL
                 );

                 CREATE TABLE IF NOT EXISTS vault_links (
                     source_entry_path TEXT NOT NULL REFERENCES vault_notes(entry_path) ON DELETE CASCADE,
                     target_ref TEXT NOT NULL,
                     target_lower TEXT NOT NULL,
                     label TEXT NOT NULL,
                     PRIMARY KEY (source_entry_path, target_ref)
                 );

                 CREATE INDEX IF NOT EXISTS idx_vault_links_target ON vault_links(target_lower);

                 CREATE TABLE IF NOT EXISTS annotations (
                     annotation_id INTEGER PRIMARY KEY AUTOINCREMENT,
                     package_id TEXT NOT NULL,
                     entry_path TEXT NOT NULL,
                     kind TEXT NOT NULL,
                     selected_quote TEXT,
                     note_body TEXT,
                     created_unix INTEGER NOT NULL
                 );

                 CREATE INDEX IF NOT EXISTS idx_annotations_doc ON annotations(package_id, entry_path);

                 CREATE TABLE IF NOT EXISTS vault_trash (
                     trash_id TEXT PRIMARY KEY,
                     original_entry_path TEXT NOT NULL,
                     title TEXT NOT NULL,
                     kind TEXT NOT NULL,
                     source_url TEXT,
                     trashed_unix INTEGER NOT NULL
                 );

                 CREATE TABLE IF NOT EXISTS vault_tags (
                     entry_path TEXT NOT NULL REFERENCES vault_notes(entry_path) ON DELETE CASCADE,
                     tag TEXT NOT NULL,
                     PRIMARY KEY (entry_path, tag)
                 );

                 CREATE INDEX IF NOT EXISTS idx_vault_tags_tag ON vault_tags(tag);

                 CREATE TABLE IF NOT EXISTS reading_progress (
                     package_id TEXT NOT NULL,
                     entry_path TEXT NOT NULL,
                     title TEXT NOT NULL,
                     scroll_ratio REAL NOT NULL,
                     heading_anchor TEXT,
                     updated_unix INTEGER NOT NULL,
                     PRIMARY KEY (package_id, entry_path)
                 );",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("vault schema init failed: {e}")))?;

        if existing_ver < VAULT_SQLITE_SCHEMA_VERSION {
            guard
                .execute_batch(&format!(
                    "PRAGMA user_version = {VAULT_SQLITE_SCHEMA_VERSION};"
                ))
                .map_err(|e| {
                    ArkError::CatalogFailure(format!("vault user_version stamp failed: {e}"))
                })?;
        }
        Ok(())
    }
}
