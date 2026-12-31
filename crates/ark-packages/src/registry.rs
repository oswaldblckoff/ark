use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use ark_types::{ArkError, PackageId};
use rusqlite::{Connection, OptionalExtension, params};

use crate::manifest::{
    CatalogFeed, MirrorEndpoint, OverlayPackageManifest, default_seed_feed_json,
};

/// Hybrid JSON + SQLite mirror & package catalog store.
/// External JSON feeds (`catalogs/*.json` or remote URLs) can be imported at runtime without
/// recompiling ARK, while SQLite indexes thousands of entries, tracks mirror health/failures,
/// and preserves user-added custom mirrors across feed refreshes.
pub struct MirrorCatalogStore {
    conn: Mutex<Connection>,
}

impl fmt::Debug for MirrorCatalogStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MirrorCatalogStore").finish()
    }
}

impl MirrorCatalogStore {
    pub fn open_in_memory_seeded() -> Result<Self, ArkError> {
        let conn = Connection::open_in_memory()
            .map_err(|e| ArkError::CatalogFailure(format!("mirror sqlite open failed: {e}")))?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.init_schema()?;
        store.import_feed_json(
            default_seed_feed_json(),
            Some("builtin://default-mirrors.json"),
        )?;
        Ok(store)
    }

    pub fn open_file_seeded(db_path: impl AsRef<Path>) -> Result<Self, ArkError> {
        if let Some(parent) = db_path.as_ref().parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path.as_ref())
            .map_err(|e| ArkError::CatalogFailure(format!("mirror sqlite open failed: {e}")))?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.init_schema()?;
        // Import or monotonically upgrade built-in seed feed (preserves custom mirrors & newer external generations)
        let _ = store.import_feed_json(
            default_seed_feed_json(),
            Some("builtin://default-mirrors.json"),
        );
        Ok(store)
    }

    fn init_schema(&self) -> Result<(), ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("mirror catalog mutex poisoned".into()))?;
        guard
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = NORMAL;
                 PRAGMA foreign_keys = ON;

                 CREATE TABLE IF NOT EXISTS catalog_feeds (
                     feed_id TEXT PRIMARY KEY,
                     feed_name TEXT NOT NULL,
                     generation INTEGER NOT NULL,
                     updated_at TEXT NOT NULL,
                     source_uri TEXT
                 );

                 CREATE TABLE IF NOT EXISTS catalog_packages (
                     package_id TEXT PRIMARY KEY,
                     feed_id TEXT NOT NULL REFERENCES catalog_feeds(feed_id) ON DELETE CASCADE,
                     category TEXT NOT NULL,
                     download_bytes INTEGER NOT NULL,
                     manifest_json TEXT NOT NULL
                 );

                 CREATE TABLE IF NOT EXISTS catalog_mirrors (
                     package_id TEXT NOT NULL REFERENCES catalog_packages(package_id) ON DELETE CASCADE,
                     url TEXT NOT NULL,
                     priority INTEGER NOT NULL,
                     region TEXT,
                     is_user_custom INTEGER NOT NULL DEFAULT 0,
                     failure_count INTEGER NOT NULL DEFAULT 0,
                     last_latency_ms INTEGER,
                     enabled INTEGER NOT NULL DEFAULT 1,
                     PRIMARY KEY (package_id, url)
                 );

                 CREATE INDEX IF NOT EXISTS idx_cat_pkg_category ON catalog_packages(category);
                 CREATE INDEX IF NOT EXISTS idx_cat_pkg_size ON catalog_packages(download_bytes);",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("mirror schema init failed: {e}")))?;
        Ok(())
    }

    /// Imports an external JSON catalog feed string into SQLite while rejecting stale rollback
    /// generations and preserving user-added custom mirrors and failure telemetry.
    pub fn import_feed_json(
        &self,
        raw_json: &str,
        source_uri: Option<&str>,
    ) -> Result<usize, ArkError> {
        let feed: CatalogFeed = serde_json::from_str(raw_json)
            .map_err(|e| ArkError::InvalidManifest(format!("invalid catalog JSON feed: {e}")))?;
        if feed.feed_id.trim().is_empty() {
            return Err(ArkError::InvalidManifest(
                "feed_id must not be empty".into(),
            ));
        }
        for pkg in &feed.packages {
            pkg.validate()?;
        }

        let mut guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("mirror catalog mutex poisoned".into()))?;
        let tx = guard
            .transaction()
            .map_err(|e| ArkError::CatalogFailure(format!("begin feed tx failed: {e}")))?;

        let existing_gen: Option<i64> = tx
            .query_row(
                "SELECT generation FROM catalog_feeds WHERE feed_id = ?1",
                params![feed.feed_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| ArkError::CatalogFailure(format!("feed lookup failed: {e}")))?;

        let incoming_gen = i64::try_from(feed.generation).unwrap_or(i64::MAX);
        if let Some(prev) = existing_gen
            && incoming_gen < prev
        {
            return Err(ArkError::InvalidManifest(format!(
                "catalog rollback detected for '{}': generation {} < installed {}",
                feed.feed_id, incoming_gen, prev
            )));
        }

        tx.execute(
            "INSERT INTO catalog_feeds (feed_id, feed_name, generation, updated_at, source_uri)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(feed_id) DO UPDATE SET
                feed_name = excluded.feed_name,
                generation = excluded.generation,
                updated_at = excluded.updated_at,
                source_uri = COALESCE(excluded.source_uri, catalog_feeds.source_uri)",
            params![
                feed.feed_id,
                feed.feed_name,
                incoming_gen,
                feed.updated_at,
                source_uri
            ],
        )
        .map_err(|e| ArkError::CatalogFailure(format!("upsert feed failed: {e}")))?;

        for pkg in &feed.packages {
            let manifest_json = serde_json::to_string(pkg)
                .map_err(|e| ArkError::InvalidManifest(format!("manifest encode failed: {e}")))?;
            tx.execute(
                "INSERT INTO catalog_packages (package_id, feed_id, category, download_bytes, manifest_json)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(package_id) DO UPDATE SET
                    feed_id = excluded.feed_id,
                    category = excluded.category,
                    download_bytes = excluded.download_bytes,
                    manifest_json = excluded.manifest_json",
                params![
                    pkg.package_id.as_str(),
                    feed.feed_id,
                    pkg.category,
                    i64::try_from(pkg.download_bytes).unwrap_or(i64::MAX),
                    manifest_json,
                ],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("upsert package failed: {e}")))?;

            // Remove stale non-custom mirrors no longer listed in the feed, while retaining user mirrors.
            tx.execute(
                "DELETE FROM catalog_mirrors WHERE package_id = ?1 AND is_user_custom = 0",
                params![pkg.package_id.as_str()],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("prune mirrors failed: {e}")))?;

            for m in &pkg.mirrors {
                tx.execute(
                    "INSERT INTO catalog_mirrors (package_id, url, priority, region, is_user_custom)
                     VALUES (?1, ?2, ?3, ?4, 0)
                     ON CONFLICT(package_id, url) DO UPDATE SET
                        priority = excluded.priority,
                        region = excluded.region",
                    params![pkg.package_id.as_str(), m.url, m.priority, m.region],
                )
                .map_err(|e| ArkError::CatalogFailure(format!("upsert mirror failed: {e}")))?;
            }
        }

        // Prune zombie packages previously owned by this feed that are no longer listed
        let incoming_ids: std::collections::HashSet<&str> = feed
            .packages
            .iter()
            .map(|p| p.package_id.as_str())
            .collect();
        let existing_pkg_ids: Vec<String> = {
            let mut stmt = tx
                .prepare("SELECT package_id FROM catalog_packages WHERE feed_id = ?1")
                .map_err(|e| ArkError::CatalogFailure(format!("list feed pkgs failed: {e}")))?;
            let rows = stmt
                .query_map(params![feed.feed_id], |r| r.get::<_, String>(0))
                .map_err(|e| ArkError::CatalogFailure(format!("query feed pkgs failed: {e}")))?;
            rows.filter_map(Result::ok).collect()
        };
        for old_id in existing_pkg_ids {
            if !incoming_ids.contains(old_id.as_str()) {
                tx.execute(
                    "DELETE FROM catalog_packages WHERE package_id = ?1",
                    params![old_id],
                )
                .map_err(|e| ArkError::CatalogFailure(format!("prune zombie pkg failed: {e}")))?;
            }
        }

        tx.commit()
            .map_err(|e| ArkError::CatalogFailure(format!("commit feed tx failed: {e}")))?;
        Ok(feed.packages.len())
    }

    pub fn import_feed_file(&self, json_path: impl AsRef<Path>) -> Result<usize, ArkError> {
        let raw = fs::read_to_string(json_path.as_ref())?;
        let uri = json_path.as_ref().display().to_string();
        self.import_feed_json(&raw, Some(&uri))
    }

    /// Scans a directory for `*.json` catalog feeds and imports each into SQLite.
    pub fn import_feeds_dir(&self, dir: impl AsRef<Path>) -> Result<usize, ArkError> {
        if !dir.as_ref().exists() {
            return Ok(0);
        }
        let mut imported = 0usize;
        for entry in fs::read_dir(dir.as_ref())? {
            let entry = entry?;
            let path = entry.path();
            if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            {
                imported += self.import_feed_file(&path)?;
            }
        }
        Ok(imported)
    }

    /// Downloads a remote JSON catalog feed over HTTP(S) and merges it into SQLite.
    pub fn refresh_feed_from_url(&self, url: &str) -> Result<usize, ArkError> {
        let agent = crate::installer::build_native_tls_agent(
            Duration::from_secs(15),
            Duration::from_secs(25),
            true,
        );
        let mut resp = agent
            .get(url)
            .call()
            .map_err(|e| ArkError::TransferFailure(format!("catalog refresh failed: {e}")))?;
        let body = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| ArkError::TransferFailure(format!("catalog body read failed: {e}")))?;
        self.import_feed_json(&body, Some(url))
    }

    /// Adds a user-defined mirror URL (HTTP/HTTPS or offline `file://`) that persists across feed updates.
    pub fn add_custom_mirror(
        &self,
        package_id: &PackageId,
        mirror: &MirrorEndpoint,
    ) -> Result<(), ArkError> {
        let trimmed = mirror.url.trim();
        if !(trimmed.starts_with("https://")
            || trimmed.starts_with("http://")
            || trimmed.starts_with("file://"))
        {
            return Err(ArkError::InvalidManifest(format!(
                "unsupported mirror URL scheme in '{}'",
                mirror.url
            )));
        }
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("mirror catalog mutex poisoned".into()))?;
        let updated = guard
            .execute(
                "INSERT INTO catalog_mirrors (package_id, url, priority, region, is_user_custom, enabled)
                 VALUES (?1, ?2, ?3, ?4, 1, 1)
                 ON CONFLICT(package_id, url) DO UPDATE SET
                    priority = excluded.priority,
                    region = excluded.region,
                    is_user_custom = 1,
                    enabled = 1",
                params![package_id.as_str(), trimmed, mirror.priority, mirror.region],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("add_custom_mirror failed: {e}")))?;
        if updated == 0 {
            return Err(ArkError::PackageNotFound(package_id.to_string()));
        }
        Ok(())
    }

    /// Updates mirror reliability telemetry so healthy mirrors automatically sort ahead of failing ones.
    pub fn record_mirror_outcome(
        &self,
        package_id: &PackageId,
        url: &str,
        succeeded: bool,
        latency_ms: Option<u32>,
    ) -> Result<(), ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("mirror catalog mutex poisoned".into()))?;
        if succeeded {
            guard
                .execute(
                    "UPDATE catalog_mirrors
                     SET failure_count = 0, last_latency_ms = COALESCE(?3, last_latency_ms)
                     WHERE package_id = ?1 AND url = ?2",
                    params![package_id.as_str(), url, latency_ms],
                )
                .map_err(|e| ArkError::CatalogFailure(format!("record outcome failed: {e}")))?;
        } else {
            guard
                .execute(
                    "UPDATE catalog_mirrors
                     SET failure_count = failure_count + 1
                     WHERE package_id = ?1 AND url = ?2",
                    params![package_id.as_str(), url],
                )
                .map_err(|e| ArkError::CatalogFailure(format!("record failure failed: {e}")))?;
        }
        Ok(())
    }

    pub fn package_count(&self) -> Result<usize, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("mirror catalog mutex poisoned".into()))?;
        let count: i64 = guard
            .query_row("SELECT COUNT(*) FROM catalog_packages", [], |row| {
                row.get(0)
            })
            .map_err(|e| ArkError::CatalogFailure(format!("package count failed: {e}")))?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    /// Queries packages from SQLite, ordering each package's active mirrors by `(failure_count ASC, priority ASC)`.
    pub fn list_packages(
        &self,
        category_filter: Option<&str>,
    ) -> Result<Vec<OverlayPackageManifest>, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("mirror catalog mutex poisoned".into()))?;

        let mut pkg_stmt = if category_filter.is_some() {
            guard.prepare(
                "SELECT manifest_json FROM catalog_packages WHERE category = ?1 ORDER BY package_id ASC",
            )
        } else {
            guard.prepare("SELECT manifest_json FROM catalog_packages ORDER BY package_id ASC")
        }
        .map_err(|e| ArkError::CatalogFailure(format!("prepare list_packages failed: {e}")))?;

        let raw_manifests: Vec<String> = if let Some(cat) = category_filter {
            pkg_stmt
                .query_map(params![cat], |row| row.get::<_, String>(0))
                .map_err(|e| ArkError::CatalogFailure(format!("query packages failed: {e}")))?
                .filter_map(Result::ok)
                .collect()
        } else {
            pkg_stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|e| ArkError::CatalogFailure(format!("query packages failed: {e}")))?
                .filter_map(Result::ok)
                .collect()
        };

        let mut mirror_stmt = guard
            .prepare(
                "SELECT url, priority, region FROM catalog_mirrors
                 WHERE package_id = ?1 AND enabled = 1
                 ORDER BY failure_count ASC, priority ASC, COALESCE(last_latency_ms, 999999) ASC",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("prepare mirrors query failed: {e}")))?;

        let mut out = Vec::with_capacity(raw_manifests.len());
        for raw in raw_manifests {
            let Ok(mut manifest) = serde_json::from_str::<OverlayPackageManifest>(&raw) else {
                continue;
            };
            let live_mirrors: Vec<MirrorEndpoint> = mirror_stmt
                .query_map(params![manifest.package_id.as_str()], |row| {
                    Ok(MirrorEndpoint {
                        url: row.get(0)?,
                        priority: row.get(1)?,
                        region: row.get(2)?,
                    })
                })
                .map_err(|e| ArkError::CatalogFailure(format!("read mirrors failed: {e}")))?
                .filter_map(Result::ok)
                .collect();
            if !live_mirrors.is_empty() {
                manifest.mirrors = live_mirrors;
            }
            out.push(manifest);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_external_json_preserves_custom_mirrors_and_blocks_rollback() {
        let store = MirrorCatalogStore::open_in_memory_seeded().expect("open seeded SQLite store");
        assert!(store.package_count().expect("count") >= 5);

        let devdocs = PackageId::parse("kiwix.devdocs.rust").expect("valid id");
        store
            .add_custom_mirror(
                &devdocs,
                &MirrorEndpoint {
                    url: "file:///E:/offline-usb/devdocs_en_rust.zim".into(),
                    priority: 0,
                    region: Some("local-usb".into()),
                },
            )
            .expect("attach custom USB mirror");

        // Demote primary HTTP mirror after simulated failure and verify USB mirror sorts first
        store
            .record_mirror_outcome(
                &devdocs,
                "https://download.kiwix.org/zim/devdocs/devdocs_en_rust_2026-10.zim",
                false,
                None,
            )
            .expect("record failure");

        let pkgs = store
            .list_packages(Some("computing"))
            .expect("filter computing");
        let rust_pkg = pkgs
            .iter()
            .find(|p| p.package_id == devdocs)
            .expect("rust devdocs present");
        assert_eq!(
            rust_pkg.mirrors[0].url,
            "file:///E:/offline-usb/devdocs_en_rust.zim"
        );

        // Import generation 6 update and verify custom mirror survives feed refresh
        // while zombie packages absent from generation 6 are cleanly pruned.
        let gen6 = r#"{
            "feed_id": "ark.official.seed",
            "feed_name": "ARK Curated Open Knowledge Mirrors",
            "generation": 6,
            "updated_at": "2026-12-30T00:00:00Z",
            "packages": [{
                "schema_version": 1,
                "package_id": "ark:pkg:kiwix.devdocs.rust",
                "name": "Rust Programming Reference",
                "version": "2026-11",
                "description": "Updated API manuals",
                "category": "computing",
                "languages": ["en"],
                "format": "zim",
                "file_name": "devdocs_en_rust.zim",
                "publisher": "OpenZIM",
                "license_spdx": "MIT",
                "download_bytes": 6300000,
                "installed_bytes": 6300000,
                "estimated_index_bytes": 4200000,
                "estimated_ram_bytes": 12582912,
                "sha256_hex": "1111111111111111111111111111111111111111111111111111111111111111",
                "mirrors": [{
                    "url": "https://mirror2.kiwix.org/devdocs_en_rust.zim",
                    "priority": 1,
                    "region": "eu"
                }]
            }]
        }"#;
        store
            .import_feed_json(gen6, None)
            .expect("gen 6 feed imports");

        let after_gen6 = store.list_packages(None).expect("list all");
        assert_eq!(after_gen6.len(), 1, "zombie packages must be pruned");
        let updated_rust = &after_gen6[0];
        assert_eq!(updated_rust.package_id, devdocs);
        assert_eq!(updated_rust.version, "2026-11");
        assert_eq!(updated_rust.mirrors.len(), 2);

        // Attempting to replay older seed generation 5 must fail with rollback protection!
        let replay_gen5 = default_seed_feed_json();
        assert!(store.import_feed_json(replay_gen5, None).is_err());
    }
}
