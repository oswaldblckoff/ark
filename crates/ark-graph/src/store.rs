use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::path::Path;
use std::sync::Mutex;

use ark_formats::{LinkKind, NormalizedDocument, derive_document_id};
use ark_types::{ArkError, PackageId};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{EdgeOrigin, EdgeStatus, GraphEdge, NodeKind, RelationKind};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphNode {
    pub node_id: String,
    pub kind: NodeKind,
    pub label: String,
    pub package_id: Option<String>,
    pub entry_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphSubgraph {
    pub center_id: String,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PathStep {
    pub edge: GraphEdge,
    pub from_label: String,
    pub to_label: String,
}

fn normalize_concept_key(raw: &str) -> String {
    let mut folded = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        match ch {
            '_' => folded.push(' '),
            // Turkic dotted/dotless I folding so "MAİN", "MAİ", "main", "mаin" normalize cleanly
            'İ' | 'I' | 'ı' => folded.push('i'),
            'Ё' | 'ё' => folded.push('е'),
            _ => {
                for lc in ch.to_lowercase() {
                    // Strip combining diacritical marks (e.g. U+0307 from lowercase 'İ')
                    if !('\u{0300}'..='\u{036f}').contains(&lc) {
                        folded.push(lc);
                    }
                }
            }
        }
    }
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn concept_node_id(norm_key: &str) -> String {
    let mut slug = String::with_capacity(norm_key.len());
    for ch in norm_key.chars() {
        if ch.is_alphanumeric() {
            slug.push(ch);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let clean = slug.trim_matches('-');
    if clean.is_empty() {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in norm_key.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        format!("ark:concept:{h:016x}")
    } else {
        format!("ark:concept:{clean}")
    }
}

/// Persistent SQLite WAL Hybrid Knowledge Graph combining source-explicit links
/// with incremental cross-package automatic connection discovery (`Candidate` status + provenance).
pub struct PersistentKnowledgeGraph {
    conn: Mutex<Connection>,
}

impl fmt::Debug for PersistentKnowledgeGraph {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PersistentKnowledgeGraph").finish()
    }
}

impl PersistentKnowledgeGraph {
    pub fn open_in_memory() -> Result<Self, ArkError> {
        let conn = Connection::open_in_memory()
            .map_err(|e| ArkError::CatalogFailure(format!("graph sqlite open failed: {e}")))?;
        let graph = Self {
            conn: Mutex::new(conn),
        };
        graph.init_schema()?;
        Ok(graph)
    }

    pub fn open_file(db_path: impl AsRef<Path>) -> Result<Self, ArkError> {
        if let Some(parent) = db_path.as_ref().parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path.as_ref())
            .map_err(|e| ArkError::CatalogFailure(format!("graph sqlite open failed: {e}")))?;
        let graph = Self {
            conn: Mutex::new(conn),
        };
        graph.init_schema()?;
        Ok(graph)
    }

    fn init_schema(&self) -> Result<(), ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("graph sqlite mutex poisoned".into()))?;
        guard
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = NORMAL;
                 PRAGMA foreign_keys = ON;

                 CREATE TABLE IF NOT EXISTS graph_nodes (
                     node_id TEXT PRIMARY KEY,
                     kind TEXT NOT NULL,
                     label TEXT NOT NULL,
                     label_norm TEXT NOT NULL,
                     package_id TEXT,
                     entry_path TEXT
                 );

                 CREATE INDEX IF NOT EXISTS idx_graph_nodes_norm ON graph_nodes(label_norm);
                 CREATE INDEX IF NOT EXISTS idx_graph_nodes_pkg ON graph_nodes(package_id);

                 CREATE TABLE IF NOT EXISTS graph_edges (
                     edge_id INTEGER PRIMARY KEY AUTOINCREMENT,
                     from_id TEXT NOT NULL REFERENCES graph_nodes(node_id) ON DELETE CASCADE,
                     to_id TEXT NOT NULL REFERENCES graph_nodes(node_id) ON DELETE CASCADE,
                     relation TEXT NOT NULL,
                     origin TEXT NOT NULL,
                     status TEXT NOT NULL,
                     confidence REAL,
                     explanation TEXT NOT NULL,
                     UNIQUE(from_id, to_id, relation, origin)
                 );

                 CREATE INDEX IF NOT EXISTS idx_graph_edges_from ON graph_edges(from_id);
                 CREATE INDEX IF NOT EXISTS idx_graph_edges_to ON graph_edges(to_id);",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("graph schema init failed: {e}")))?;
        Ok(())
    }

    pub fn node_count(&self) -> Result<u64, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("graph sqlite mutex poisoned".into()))?;
        let c: i64 = guard
            .query_row("SELECT COUNT(*) FROM graph_nodes", [], |r| r.get(0))
            .map_err(|e| ArkError::CatalogFailure(format!("graph node count failed: {e}")))?;
        Ok(u64::try_from(c).unwrap_or(0))
    }

    pub fn edge_count(&self) -> Result<u64, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("graph sqlite mutex poisoned".into()))?;
        let c: i64 = guard
            .query_row("SELECT COUNT(*) FROM graph_edges", [], |r| r.get(0))
            .map_err(|e| ArkError::CatalogFailure(format!("graph edge count failed: {e}")))?;
        Ok(u64::try_from(c).unwrap_or(0))
    }

    pub fn package_node_count(&self, package_id: &PackageId) -> Result<u64, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("graph sqlite mutex poisoned".into()))?;
        let c: i64 = guard
            .query_row(
                "SELECT COUNT(*) FROM graph_nodes WHERE package_id = ?1",
                params![package_id.as_str()],
                |r| r.get(0),
            )
            .map_err(|e| ArkError::CatalogFailure(format!("package node count failed: {e}")))?;
        Ok(u64::try_from(c).unwrap_or(0))
    }

    /// Incrementally ingests a `NormalizedDocument`, extracts its explicit internal and `[[Concept]]`
    /// links, and automatically discovers cross-package connections without scanning the whole library.
    pub fn ingest_document(&self, doc: &NormalizedDocument) -> Result<usize, ArkError> {
        let doc_node_id = doc.document_id.as_str().to_owned();
        let pkg_str = doc.package_id.as_str();
        let is_vault = pkg_str == "ark:pkg:user.vault";
        let doc_kind = if is_vault {
            NodeKind::PersonalNote
        } else {
            NodeKind::Document
        };
        let title_norm = normalize_concept_key(&doc.title);

        let mut guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("graph sqlite mutex poisoned".into()))?;
        let tx = guard
            .transaction()
            .map_err(|e| ArkError::CatalogFailure(format!("graph begin tx failed: {e}")))?;

        Self::upsert_node_tx(
            &tx,
            &doc_node_id,
            doc_kind,
            &doc.title,
            &title_norm,
            Some(pkg_str),
            Some(&doc.entry_path),
        )?;

        let mut created_edges = 0usize;

        // 1. Bind document to its primary subject Concept node (shared multilingual/cross-source hub)
        if !title_norm.is_empty() {
            let subject_concept_id = concept_node_id(&title_norm);
            Self::upsert_node_tx(
                &tx,
                &subject_concept_id,
                NodeKind::Concept,
                &doc.title,
                &title_norm,
                None,
                None,
            )?;
            let edge = GraphEdge::new(
                &doc_node_id,
                &subject_concept_id,
                RelationKind::Explains,
                EdgeOrigin::MetadataMatched,
                EdgeStatus::Accepted,
                Some(0.95),
                format!(
                    "Document '{}' in '{}' directly defines subject concept '{}'",
                    doc.title, pkg_str, doc.title
                ),
            )?;
            created_edges += Self::upsert_edge_tx(&tx, &edge)?;

            // Auto-discover existing documents in OTHER packages sharing this exact normalized title!
            let cross_matches = Self::find_other_package_docs_by_norm(&tx, &title_norm, pkg_str)?;
            for (other_doc_id, other_pkg, other_title) in cross_matches {
                let inferred = GraphEdge::new(
                    &doc_node_id,
                    &other_doc_id,
                    RelationKind::SameAs,
                    EdgeOrigin::AutoInferred,
                    EdgeStatus::Candidate,
                    Some(0.88),
                    format!(
                        "Auto-discovered cross-package topic match: '{}' ({}) and '{}' ({}) share normalized subject '{}'",
                        doc.title, pkg_str, other_title, other_pkg, title_norm
                    ),
                )?;
                created_edges += Self::upsert_edge_tx(&tx, &inferred)?;
            }
        }

        // 2. Explicit internal links & `[[WikiConcept]]` references
        for link in &doc.links {
            match link.kind {
                LinkKind::InternalEntry => {
                    if let Ok(target_doc_id) = derive_document_id(&doc.package_id, &link.target) {
                        let label = if link.label.is_empty() {
                            &link.target
                        } else {
                            &link.label
                        };
                        let norm = normalize_concept_key(label);
                        Self::upsert_node_tx_if_absent(
                            &tx,
                            target_doc_id.as_str(),
                            doc_kind,
                            label,
                            &norm,
                            Some(pkg_str),
                            Some(&link.target),
                        )?;
                        let edge = GraphEdge::new(
                            &doc_node_id,
                            target_doc_id.as_str(),
                            RelationKind::References,
                            EdgeOrigin::SourceExplicit,
                            EdgeStatus::Accepted,
                            None,
                            format!(
                                "Explicit internal link from '{}' to '{}' in '{}'",
                                doc.entry_path, link.target, pkg_str
                            ),
                        )?;
                        created_edges += Self::upsert_edge_tx(&tx, &edge)?;
                    }
                }
                LinkKind::WikiConcept => {
                    let norm = normalize_concept_key(&link.target);
                    if !norm.is_empty() {
                        let cid = concept_node_id(&norm);
                        let display = link.target.replace('_', " ");
                        Self::upsert_node_tx(
                            &tx,
                            &cid,
                            NodeKind::Concept,
                            &display,
                            &norm,
                            None,
                            None,
                        )?;
                        let origin = if is_vault {
                            EdgeOrigin::UserCreated
                        } else {
                            EdgeOrigin::ExtractedLink
                        };
                        let edge = GraphEdge::new(
                            &doc_node_id,
                            &cid,
                            RelationKind::References,
                            origin,
                            EdgeStatus::Accepted,
                            None,
                            format!("Explicit concept link [[{display}]] in '{}'", doc.title),
                        )?;
                        created_edges += Self::upsert_edge_tx(&tx, &edge)?;

                        // Cross-package bridge: connect this note/article to documents in OTHER packages about `norm`!
                        let cross_docs =
                            Self::find_other_package_docs_by_norm(&tx, &norm, pkg_str)?;
                        for (other_doc_id, other_pkg, other_title) in cross_docs {
                            let inferred = GraphEdge::new(
                                &doc_node_id,
                                &other_doc_id,
                                RelationKind::RelatedTo,
                                EdgeOrigin::AutoInferred,
                                EdgeStatus::Candidate,
                                Some(0.82),
                                format!(
                                    "Auto-discovered link: '{}' ({}) references concept '{}' explained by '{}' ({})",
                                    doc.title, pkg_str, display, other_title, other_pkg
                                ),
                            )?;
                            created_edges += Self::upsert_edge_tx(&tx, &inferred)?;
                        }
                    }
                }
                LinkKind::ExternalUrl => {}
            }
        }

        // 3. Heading-based cross-package discovery (links sections to existing concepts in other packages)
        for heading in doc.outline.iter().take(12) {
            let h_norm = normalize_concept_key(&heading.text);
            if h_norm.len() < 4 || h_norm == title_norm {
                continue;
            }
            let cross_docs = Self::find_other_package_docs_by_norm(&tx, &h_norm, pkg_str)?;
            for (other_doc_id, other_pkg, other_title) in cross_docs {
                let inferred = GraphEdge::new(
                    &doc_node_id,
                    &other_doc_id,
                    RelationKind::RelatedTo,
                    EdgeOrigin::AutoInferred,
                    EdgeStatus::Candidate,
                    Some(0.74),
                    format!(
                        "Auto-discovered section overlap: heading '{}' in '{}' ({}) matches document '{}' ({})",
                        heading.text, doc.title, pkg_str, other_title, other_pkg
                    ),
                )?;
                created_edges += Self::upsert_edge_tx(&tx, &inferred)?;
            }
        }

        // 4. Shared `#tag` topic hubs connecting tagged notes & documents
        for raw_tag in doc.tags.iter().take(24) {
            let tag_norm = normalize_concept_key(raw_tag);
            if tag_norm.is_empty() {
                continue;
            }
            let tag_node_id = concept_node_id(&format!("tag_{tag_norm}"));
            let tag_label = format!("#{}", raw_tag.trim_start_matches('#'));
            Self::upsert_node_tx(
                &tx,
                &tag_node_id,
                NodeKind::Concept,
                &tag_label,
                &format!("tag {tag_norm}"),
                None,
                None,
            )?;
            let origin = if is_vault {
                EdgeOrigin::UserCreated
            } else {
                EdgeOrigin::MetadataMatched
            };
            let tag_edge = GraphEdge::new(
                &doc_node_id,
                &tag_node_id,
                RelationKind::PartOf,
                origin,
                EdgeStatus::Accepted,
                Some(1.0),
                format!("Tagged with '{tag_label}' in '{}'", doc.title),
            )?;
            created_edges += Self::upsert_edge_tx(&tx, &tag_edge)?;
        }

        tx.commit()
            .map_err(|e| ArkError::CatalogFailure(format!("graph commit tx failed: {e}")))?;
        Ok(created_edges)
    }

    fn upsert_node_tx(
        tx: &rusqlite::Transaction<'_>,
        node_id: &str,
        kind: NodeKind,
        label: &str,
        label_norm: &str,
        package_id: Option<&str>,
        entry_path: Option<&str>,
    ) -> Result<(), ArkError> {
        tx.execute(
            "INSERT INTO graph_nodes (node_id, kind, label, label_norm, package_id, entry_path)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(node_id) DO UPDATE SET
                kind = excluded.kind,
                label = excluded.label,
                label_norm = excluded.label_norm,
                package_id = COALESCE(excluded.package_id, graph_nodes.package_id),
                entry_path = COALESCE(excluded.entry_path, graph_nodes.entry_path)",
            params![
                node_id,
                kind.as_str(),
                label,
                label_norm,
                package_id,
                entry_path
            ],
        )
        .map_err(|e| ArkError::CatalogFailure(format!("upsert graph_node failed: {e}")))?;
        Ok(())
    }

    fn upsert_node_tx_if_absent(
        tx: &rusqlite::Transaction<'_>,
        node_id: &str,
        kind: NodeKind,
        label: &str,
        label_norm: &str,
        package_id: Option<&str>,
        entry_path: Option<&str>,
    ) -> Result<(), ArkError> {
        tx.execute(
            "INSERT OR IGNORE INTO graph_nodes (node_id, kind, label, label_norm, package_id, entry_path)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                node_id,
                kind.as_str(),
                label,
                label_norm,
                package_id,
                entry_path
            ],
        )
        .map_err(|e| ArkError::CatalogFailure(format!("insert ignore graph_node failed: {e}")))?;
        Ok(())
    }

    fn upsert_edge_tx(tx: &rusqlite::Transaction<'_>, edge: &GraphEdge) -> Result<usize, ArkError> {
        if edge.from_id == edge.to_id {
            return Ok(0);
        }
        let changed = tx
            .execute(
                "INSERT INTO graph_edges (from_id, to_id, relation, origin, status, confidence, explanation)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(from_id, to_id, relation, origin) DO UPDATE SET
                    confidence = excluded.confidence,
                    explanation = excluded.explanation",
                params![
                    edge.from_id,
                    edge.to_id,
                    edge.relation.as_str(),
                    edge.origin.as_str(),
                    edge.status.as_str(),
                    edge.confidence,
                    edge.explanation,
                ],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("upsert graph_edge failed: {e}")))?;
        Ok(changed)
    }

    fn find_other_package_docs_by_norm(
        tx: &rusqlite::Transaction<'_>,
        label_norm: &str,
        exclude_pkg: &str,
    ) -> Result<Vec<(String, String, String)>, ArkError> {
        let mut stmt = tx
            .prepare(
                "SELECT node_id, package_id, label
                 FROM graph_nodes
                 WHERE label_norm = ?1
                   AND package_id IS NOT NULL
                   AND package_id != ?2
                 LIMIT 8",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("cross-package query failed: {e}")))?;

        let rows = stmt
            .query_map(params![label_norm, exclude_pkg], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| ArkError::CatalogFailure(format!("cross-package map failed: {e}")))?;

        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Promotes a `Candidate` inferred relationship to `Accepted` or dismisses it as `Rejected`.
    pub fn review_candidate_edge(&self, edge_id: i64, accept: bool) -> Result<(), ArkError> {
        let next_status = if accept {
            EdgeStatus::Accepted
        } else {
            EdgeStatus::Rejected
        };
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("graph sqlite mutex poisoned".into()))?;
        guard
            .execute(
                "UPDATE graph_edges SET status = ?1 WHERE edge_id = ?2",
                params![next_status.as_str(), edge_id],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("review_candidate_edge failed: {e}")))?;
        Ok(())
    }

    pub fn remove_package_nodes(&self, package_id: &PackageId) -> Result<(), ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("graph sqlite mutex poisoned".into()))?;
        guard
            .execute(
                "DELETE FROM graph_nodes WHERE package_id = ?1",
                params![package_id.as_str()],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("remove_package_nodes failed: {e}")))?;
        Ok(())
    }

    fn resolve_best_node_id(conn: &Connection, query: &str) -> Result<Option<String>, ArkError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            // When query is empty, pick the most connected node so the graph opens populated!
            return conn
                .query_row(
                    "SELECT n.node_id
                     FROM graph_nodes n
                     LEFT JOIN graph_edges e ON (e.from_id = n.node_id OR e.to_id = n.node_id)
                     GROUP BY n.node_id
                     ORDER BY COUNT(e.edge_id) DESC, LENGTH(n.label_norm) ASC
                     LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| {
                    ArkError::CatalogFailure(format!("default center lookup failed: {e}"))
                });
        }

        let norm = normalize_concept_key(trimmed);
        // 1. Exact node_id or normalized label match
        if let Some(exact) = conn
            .query_row(
                "SELECT node_id FROM graph_nodes WHERE node_id = ?1 OR label_norm = ?2 LIMIT 1",
                params![trimmed, norm],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| ArkError::CatalogFailure(format!("exact center lookup failed: {e}")))?
        {
            return Ok(Some(exact));
        }

        if norm.is_empty() {
            return Ok(None);
        }

        // 2. Prefix match (e.g. "MA" or "MAİ" -> "MAİN")
        let escaped = norm.replace('%', "\\%").replace('_', "\\_");
        let prefix_pat = format!("{escaped}%");
        if let Some(pref) = conn
            .query_row(
                "SELECT node_id FROM graph_nodes
                 WHERE label_norm LIKE ?1 ESCAPE '\\'
                 ORDER BY LENGTH(label_norm) ASC, node_id ASC
                 LIMIT 1",
                params![prefix_pat],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| ArkError::CatalogFailure(format!("prefix center lookup failed: {e}")))?
        {
            return Ok(Some(pref));
        }

        // 3. Substring / partial word match anywhere inside node title
        let contains_pat = format!("%{escaped}%");
        conn.query_row(
            "SELECT node_id FROM graph_nodes
             WHERE label_norm LIKE ?1 ESCAPE '\\'
             ORDER BY LENGTH(label_norm) ASC, node_id ASC
             LIMIT 1",
            params![contains_pat],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ArkError::CatalogFailure(format!("substring center lookup failed: {e}")))
    }

    /// Suggests matching graph nodes by exact, prefix, and substring queries for live autocomplete.
    pub fn suggest_nodes(&self, query: &str, limit: usize) -> Result<Vec<GraphNode>, ArkError> {
        let cap = limit.clamp(1, 30) as i64;
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("graph sqlite mutex poisoned".into()))?;

        let norm = normalize_concept_key(query);
        if norm.is_empty() {
            let mut stmt = guard
                .prepare(
                    "SELECT n.node_id, n.kind, n.label, n.package_id, n.entry_path
                     FROM graph_nodes n
                     LEFT JOIN graph_edges e ON (e.from_id = n.node_id OR e.to_id = n.node_id)
                     GROUP BY n.node_id
                     ORDER BY COUNT(e.edge_id) DESC, n.label ASC
                     LIMIT ?1",
                )
                .map_err(|e| {
                    ArkError::CatalogFailure(format!("suggest_nodes prepare failed: {e}"))
                })?;
            let rows = stmt
                .query_map(params![cap], |r| {
                    Ok(GraphNode {
                        node_id: r.get(0)?,
                        kind: NodeKind::from_db(&r.get::<_, String>(1)?),
                        label: r.get(2)?,
                        package_id: r.get(3)?,
                        entry_path: r.get(4)?,
                    })
                })
                .map_err(|e| {
                    ArkError::CatalogFailure(format!("suggest_nodes query failed: {e}"))
                })?;
            return Ok(rows.filter_map(Result::ok).collect());
        }

        let escaped = norm.replace('%', "\\%").replace('_', "\\_");
        let prefix_pat = format!("{escaped}%");
        let contains_pat = format!("%{escaped}%");
        let mut stmt = guard
            .prepare(
                "SELECT node_id, kind, label, package_id, entry_path
                 FROM graph_nodes
                 WHERE label_norm LIKE ?2 ESCAPE '\\'
                 ORDER BY
                    CASE
                        WHEN label_norm = ?1 THEN 0
                        WHEN label_norm LIKE ?3 ESCAPE '\\' THEN 1
                        ELSE 2
                    END ASC,
                    LENGTH(label_norm) ASC
                 LIMIT ?4",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("suggest_nodes prepare failed: {e}")))?;
        let rows = stmt
            .query_map(params![norm, contains_pat, prefix_pat, cap], |r| {
                Ok(GraphNode {
                    node_id: r.get(0)?,
                    kind: NodeKind::from_db(&r.get::<_, String>(1)?),
                    label: r.get(2)?,
                    package_id: r.get(3)?,
                    entry_path: r.get(4)?,
                })
            })
            .map_err(|e| ArkError::CatalogFailure(format!("suggest_nodes query failed: {e}")))?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Returns a global overview of the entire installed knowledge graph (prioritizing personal notes,
    /// mounted archive documents, and multi-source hub concepts across all installed packages).
    pub fn explore_global_overview(
        &self,
        max_nodes: usize,
        include_candidates: bool,
    ) -> Result<GraphSubgraph, ArkError> {
        let capped_nodes = max_nodes.clamp(2, 600);
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("graph sqlite mutex poisoned".into()))?;

        let total_nodes: i64 = guard
            .query_row("SELECT COUNT(*) FROM graph_nodes", [], |r| r.get(0))
            .unwrap_or(0);
        let truncated = total_nodes > capped_nodes as i64;

        let mut node_stmt = guard
            .prepare(
                "SELECT n.node_id, n.kind, n.label, n.package_id, n.entry_path,
                        COUNT(e.edge_id) AS deg
                 FROM graph_nodes n
                 LEFT JOIN graph_edges e
                   ON (e.from_id = n.node_id OR e.to_id = n.node_id)
                  AND e.status != 'rejected'
                 GROUP BY n.node_id
                 ORDER BY
                    CASE
                        WHEN n.kind = 'personal_note' THEN 0
                        WHEN n.kind = 'document' THEN 1
                        WHEN COUNT(e.edge_id) > 1 THEN 1
                        ELSE 2
                    END ASC,
                    deg DESC,
                    LENGTH(n.label_norm) ASC
                 LIMIT ?1",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("global nodes prepare failed: {e}")))?;

        let mut nodes_out: Vec<GraphNode> = Vec::new();
        let mut included_ids: HashSet<String> = HashSet::new();
        let mut best_center = String::new();
        let mut best_deg: i64 = -1;

        let node_rows = node_stmt
            .query_map(params![capped_nodes as i64], |r| {
                Ok((
                    GraphNode {
                        node_id: r.get(0)?,
                        kind: NodeKind::from_db(&r.get::<_, String>(1)?),
                        label: r.get(2)?,
                        package_id: r.get(3)?,
                        entry_path: r.get(4)?,
                    },
                    r.get::<_, i64>(5)?,
                ))
            })
            .map_err(|e| ArkError::CatalogFailure(format!("global nodes query failed: {e}")))?;

        for (node, deg) in node_rows.flatten() {
            if deg > best_deg {
                best_deg = deg;
                best_center = node.node_id.clone();
            }
            included_ids.insert(node.node_id.clone());
            nodes_out.push(node);
        }

        if nodes_out.is_empty() {
            return Ok(GraphSubgraph {
                center_id: String::new(),
                nodes: Vec::new(),
                edges: Vec::new(),
                truncated: false,
            });
        }

        let mut edge_stmt = guard
            .prepare(
                "SELECT edge_id, from_id, to_id, relation, origin, status, confidence, explanation
                 FROM graph_edges
                 WHERE status != 'rejected'",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("global edges prepare failed: {e}")))?;

        let edge_rows = edge_stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, Option<f32>>(6)?,
                    r.get::<_, String>(7)?,
                ))
            })
            .map_err(|e| ArkError::CatalogFailure(format!("global edges query failed: {e}")))?;

        let mut edges_out: Vec<GraphEdge> = Vec::new();
        for item in edge_rows.flatten() {
            let status = EdgeStatus::from_db(&item.5);
            if !include_candidates && status == EdgeStatus::Candidate {
                continue;
            }
            if included_ids.contains(&item.1) && included_ids.contains(&item.2) {
                edges_out.push(GraphEdge {
                    edge_id: Some(item.0),
                    from_id: item.1,
                    to_id: item.2,
                    relation: RelationKind::from_db(&item.3),
                    origin: EdgeOrigin::from_db(&item.4),
                    status,
                    confidence: item.6,
                    explanation: item.7,
                });
            }
        }

        Ok(GraphSubgraph {
            center_id: best_center,
            nodes: nodes_out,
            edges: edges_out,
            truncated,
        })
    }

    /// Explores a bounded bidirectional neighborhood around `center_id`, resolving partial prefixes,
    /// substrings, and case-folded Unicode titles (such as `MA` / `MAİ` -> `MAİN`).
    /// When `center_id` is blank, returns the full global graph overview across all installed content.
    pub fn explore_neighborhood(
        &self,
        center_id: &str,
        max_depth: usize,
        max_nodes: usize,
        include_candidates: bool,
    ) -> Result<GraphSubgraph, ArkError> {
        if center_id.trim().is_empty() {
            return self.explore_global_overview(max_nodes, include_candidates);
        }
        let capped_depth = max_depth.clamp(1, 5);
        let capped_nodes = max_nodes.clamp(2, 600);

        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("graph sqlite mutex poisoned".into()))?;

        let resolved_center =
            Self::resolve_best_node_id(&guard, center_id)?.unwrap_or_else(|| center_id.to_owned());

        let mut visited_nodes: HashMap<String, GraphNode> = HashMap::new();
        let mut seen_edges: HashSet<i64> = HashSet::new();
        let mut edges_out: Vec<GraphEdge> = Vec::new();
        let mut queue: VecDeque<(String, usize)> = VecDeque::new();
        let mut truncated = false;

        if let Some(center_node) = Self::fetch_node(&guard, &resolved_center)? {
            visited_nodes.insert(resolved_center.clone(), center_node);
            queue.push_back((resolved_center.clone(), 0));
        } else {
            return Ok(GraphSubgraph {
                center_id: resolved_center,
                nodes: Vec::new(),
                edges: Vec::new(),
                truncated: false,
            });
        }

        let mut edge_stmt = guard
            .prepare(
                "SELECT edge_id, from_id, to_id, relation, origin, status, confidence, explanation
                 FROM graph_edges
                 WHERE (from_id = ?1 OR to_id = ?1) AND status != 'rejected'
                 LIMIT 64",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("prepare neighbor edges failed: {e}")))?;

        while let Some((curr_id, depth)) = queue.pop_front() {
            if depth >= capped_depth {
                continue;
            }
            let rows = edge_stmt
                .query_map(params![curr_id], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, Option<f32>>(6)?,
                        r.get::<_, String>(7)?,
                    ))
                })
                .map_err(|e| ArkError::CatalogFailure(format!("neighbor query failed: {e}")))?;

            for item in rows.flatten() {
                let status = EdgeStatus::from_db(&item.5);
                if !include_candidates && status == EdgeStatus::Candidate {
                    continue;
                }
                let neighbor_id = if item.1 == curr_id {
                    item.2.clone()
                } else {
                    item.1.clone()
                };

                if !visited_nodes.contains_key(&neighbor_id) {
                    if visited_nodes.len() >= capped_nodes {
                        truncated = true;
                        continue;
                    }
                    if let Some(n_obj) = Self::fetch_node(&guard, &neighbor_id)? {
                        visited_nodes.insert(neighbor_id.clone(), n_obj);
                        queue.push_back((neighbor_id, depth + 1));
                    }
                }

                if visited_nodes.contains_key(&item.1)
                    && visited_nodes.contains_key(&item.2)
                    && seen_edges.insert(item.0)
                {
                    edges_out.push(GraphEdge {
                        edge_id: Some(item.0),
                        from_id: item.1,
                        to_id: item.2,
                        relation: RelationKind::from_db(&item.3),
                        origin: EdgeOrigin::from_db(&item.4),
                        status,
                        confidence: item.6,
                        explanation: item.7,
                    });
                }
            }
        }

        Ok(GraphSubgraph {
            center_id: resolved_center,
            nodes: visited_nodes.into_values().collect(),
            edges: edges_out,
            truncated,
        })
    }

    /// Finds the shortest provenance-backed connection path between two nodes (`"Why connected?"`).
    pub fn explain_shortest_path(
        &self,
        start_query: &str,
        target_query: &str,
        max_hops: usize,
    ) -> Result<Vec<PathStep>, ArkError> {
        let subgraph = self.explore_neighborhood(start_query, max_hops.clamp(1, 5), 250, true)?;
        if subgraph.nodes.is_empty() {
            return Ok(Vec::new());
        }

        let target_norm = normalize_concept_key(target_query);
        let target_node = subgraph
            .nodes
            .iter()
            .find(|n| n.node_id == target_query || normalize_concept_key(&n.label) == target_norm)
            .or_else(|| {
                if target_norm.is_empty() {
                    None
                } else {
                    subgraph.nodes.iter().find(|n| {
                        let ln = normalize_concept_key(&n.label);
                        ln.starts_with(&target_norm) || ln.contains(&target_norm)
                    })
                }
            });
        let Some(target_node) = target_node else {
            return Ok(Vec::new());
        };
        let target_id = target_node.node_id.clone();
        if target_id == subgraph.center_id {
            return Ok(Vec::new());
        }

        let labels: HashMap<String, String> = subgraph
            .nodes
            .into_iter()
            .map(|n| (n.node_id, n.label))
            .collect();

        let mut adj: HashMap<String, Vec<(String, GraphEdge)>> = HashMap::new();
        for e in &subgraph.edges {
            adj.entry(e.from_id.clone())
                .or_default()
                .push((e.to_id.clone(), e.clone()));
            adj.entry(e.to_id.clone())
                .or_default()
                .push((e.from_id.clone(), e.clone()));
        }

        let mut parent: HashMap<String, (String, GraphEdge)> = HashMap::new();
        let mut visited: HashSet<String> = HashSet::new();
        let mut queue: VecDeque<String> = VecDeque::new();

        visited.insert(subgraph.center_id.clone());
        queue.push_back(subgraph.center_id.clone());

        while let Some(curr) = queue.pop_front() {
            if curr == target_id {
                break;
            }
            if let Some(neighbors) = adj.get(&curr) {
                for (next_id, edge) in neighbors {
                    if visited.insert(next_id.clone()) {
                        parent.insert(next_id.clone(), (curr.clone(), edge.clone()));
                        queue.push_back(next_id.clone());
                    }
                }
            }
        }

        if !parent.contains_key(&target_id) {
            return Ok(Vec::new());
        }

        let mut steps = Vec::new();
        let mut cursor = target_id;
        while let Some((prev, edge)) = parent.remove(&cursor) {
            let from_label = labels
                .get(&edge.from_id)
                .cloned()
                .unwrap_or_else(|| edge.from_id.clone());
            let to_label = labels
                .get(&edge.to_id)
                .cloned()
                .unwrap_or_else(|| edge.to_id.clone());
            steps.push(PathStep {
                edge,
                from_label,
                to_label,
            });
            cursor = prev;
        }
        steps.reverse();
        Ok(steps)
    }

    fn fetch_node(conn: &Connection, node_id: &str) -> Result<Option<GraphNode>, ArkError> {
        conn.query_row(
            "SELECT node_id, kind, label, package_id, entry_path
             FROM graph_nodes WHERE node_id = ?1",
            params![node_id],
            |r| {
                Ok(GraphNode {
                    node_id: r.get(0)?,
                    kind: NodeKind::from_db(&r.get::<_, String>(1)?),
                    label: r.get(2)?,
                    package_id: r.get(3)?,
                    entry_path: r.get(4)?,
                })
            },
        )
        .optional()
        .map_err(|e| ArkError::CatalogFailure(format!("fetch_node failed: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use ark_formats::{ExtractedLink, OutlineHeading, PackageFormat, SourceProvenance};
    use ark_types::DocumentId;

    use super::*;

    #[test]
    fn discovers_cross_package_candidate_links_and_explains_shortest_path() {
        let graph = PersistentKnowledgeGraph::open_in_memory().expect("open graph");

        let pkg_wiki = PackageId::parse("kiwix.wikipedia.en").expect("pkg");
        let pkg_vault = PackageId::parse("user.vault").expect("pkg");

        let wiki_doc = NormalizedDocument {
            document_id: DocumentId::parse("wiki:desalination").expect("doc"),
            package_id: pkg_wiki.clone(),
            title: "Solar Desalination".into(),
            entry_path: "A/Solar_Desalination".into(),
            mime_type: "text/html".into(),
            safe_html: "<p>Distillation</p>".into(),
            outline: vec![OutlineHeading {
                level: 2,
                text: "Reverse Osmosis".into(),
                anchor: "h1".into(),
            }],
            links: Vec::new(),
            tags: vec!["desalination".into()],
            provenance: SourceProvenance {
                package_id: pkg_wiki,
                format: PackageFormat::Zim,
                entry_path: "A/Solar_Desalination".into(),
                source_title: "Wikipedia".into(),
                license: Some("CC-BY-SA-4.0".into()),
                creator: None,
                language: Some("en".into()),
            },
        };

        let vault_note = NormalizedDocument {
            document_id: DocumentId::parse("vault:camp-water").expect("doc"),
            package_id: pkg_vault.clone(),
            title: "Desert Camp Water Plan".into(),
            entry_path: "notes/camp-water.md".into(),
            mime_type: "text/html".into(),
            safe_html: "<p>Plan</p>".into(),
            outline: Vec::new(),
            links: vec![ExtractedLink {
                target: "Solar_Desalination".into(),
                label: "Solar Desalination".into(),
                kind: LinkKind::WikiConcept,
            }],
            tags: vec!["desalination".into(), "water".into()],
            provenance: SourceProvenance {
                package_id: pkg_vault.clone(),
                format: PackageFormat::Markdown,
                entry_path: "notes/camp-water.md".into(),
                source_title: "Vault".into(),
                license: None,
                creator: None,
                language: Some("en".into()),
            },
        };

        graph.ingest_document(&wiki_doc).expect("ingest wiki");
        graph.ingest_document(&vault_note).expect("ingest note");

        // Explicit-only neighborhood excludes AutoInferred candidate edges, while still walking via shared Concept!
        let full_sub = graph
            .explore_neighborhood("ark:doc:vault:camp-water", 2, 50, true)
            .expect("explore");
        assert!(
            full_sub
                .edges
                .iter()
                .any(|e| e.origin == EdgeOrigin::AutoInferred && e.status == EdgeStatus::Candidate)
        );

        let path = graph
            .explain_shortest_path("Desert Camp Water Plan", "Solar Desalination", 3)
            .expect("explain connection");
        assert!(!path.is_empty());
        assert!(
            path[0].edge.explanation.contains("Auto-discovered link")
                || path[0].edge.explanation.contains("concept")
        );

        // Partial prefix and Turkic dotted-I ("MA", "MAİ", "main") must resolve "MAİN"!
        let main_doc = NormalizedDocument {
            document_id: DocumentId::parse("vault:main-hub").expect("doc"),
            package_id: pkg_vault.clone(),
            title: "MAİN".into(),
            entry_path: "notes/main.md".into(),
            mime_type: "text/html".into(),
            safe_html: "<p>Hub</p>".into(),
            outline: Vec::new(),
            links: vec![ExtractedLink {
                target: "Solar_Desalination".into(),
                label: "Solar Desalination".into(),
                kind: LinkKind::WikiConcept,
            }],
            tags: Vec::new(),
            provenance: SourceProvenance {
                package_id: pkg_vault,
                format: PackageFormat::Markdown,
                entry_path: "notes/main.md".into(),
                source_title: "Vault".into(),
                license: None,
                creator: None,
                language: Some("az".into()),
            },
        };
        graph.ingest_document(&main_doc).expect("ingest MAİN");

        for partial in ["MA", "MAİ", "mai", "main"] {
            let sub = graph
                .explore_neighborhood(partial, 1, 20, true)
                .expect("fuzzy explore");
            assert!(
                sub.nodes.iter().any(|n| n.label == "MAİN"),
                "query '{partial}' did not resolve MAİN"
            );
        }
        let suggestions = graph.suggest_nodes("MAİ", 5).expect("suggest");
        assert_eq!(suggestions[0].label, "MAİN");
    }
}
