pub mod catalog;
pub mod coordinator;
pub mod index;
pub mod manifest;

use std::collections::HashMap;

use ark_types::{DocumentId, PackageId};
use serde::{Deserialize, Serialize};

pub use catalog::{CatalogDocumentRecord, GlobalCatalog};
pub use coordinator::{IndexProgress, SearchCoordinator};
pub use index::{PackageTextIndex, strip_html_to_plain_text};
pub use manifest::{
    ARK_ANALYZER_NAME, ARKIDX_MANIFEST_FILE, ARKIDX_SCHEMA_VERSION, ArkIdxManifest, IndexBuildState,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
    Exact,
    Lexical,
    Hybrid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchQuery {
    pub text: String,
    pub mode: SearchMode,
    pub package_filter: Vec<PackageId>,
    pub languages: Vec<String>,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub document_id: DocumentId,
    pub package_id: PackageId,
    pub entry_path: String,
    pub title: String,
    pub snippet: String,
    pub language: String,
    pub raw_score: f32,
    pub match_signals: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FusedSearchResult {
    pub document_id: DocumentId,
    pub package_id: PackageId,
    pub entry_path: String,
    pub title: String,
    pub snippet: String,
    pub language: String,
    pub rrf_score: f32,
    pub contributing_indexes: usize,
    pub match_signals: Vec<String>,
}

/// Default smoothing constant `k` for Reciprocal Rank Fusion (`1 / (k + rank)`).
pub const DEFAULT_RRF_K: f32 = 60.0;

/// Merges independent ranked lists from per-package indexes using Reciprocal Rank Fusion (RRF),
/// avoiding invalid comparisons of raw BM25 scores across differently sized corpora.
pub fn fuse_ranked_results(
    ranked_lists: &[Vec<SearchHit>],
    k: f32,
    limit: usize,
) -> Vec<FusedSearchResult> {
    if limit == 0 {
        return Vec::new();
    }
    let smoothing = k.max(1.0);
    let mut merged: HashMap<DocumentId, FusedSearchResult> = HashMap::new();

    for list in ranked_lists {
        for (idx, hit) in list.iter().enumerate() {
            let rank = (idx + 1) as f32;
            let contribution = 1.0 / (smoothing + rank);

            merged
                .entry(hit.document_id.clone())
                .and_modify(|existing| {
                    existing.rrf_score += contribution;
                    existing.contributing_indexes += 1;
                    for sig in &hit.match_signals {
                        if !existing.match_signals.contains(sig) {
                            existing.match_signals.push(sig.clone());
                        }
                    }
                })
                .or_insert_with(|| FusedSearchResult {
                    document_id: hit.document_id.clone(),
                    package_id: hit.package_id.clone(),
                    entry_path: hit.entry_path.clone(),
                    title: hit.title.clone(),
                    snippet: hit.snippet.clone(),
                    language: hit.language.clone(),
                    rrf_score: contribution,
                    contributing_indexes: 1,
                    match_signals: hit.match_signals.clone(),
                });
        }
    }

    let mut results: Vec<FusedSearchResult> = merged.into_values().collect();
    results.sort_by(|a, b| {
        b.rrf_score
            .total_cmp(&a.rrf_score)
            .then_with(|| a.document_id.cmp(&b.document_id))
    });
    results.truncate(limit);
    results
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use ark_formats::MarkdownPackageReader;

    use super::*;

    #[test]
    fn fuses_independent_package_rankings_deterministically() {
        let pkg_wiki = PackageId::parse("wikipedia.en").expect("valid pkg");
        let pkg_med = PackageId::parse("med.handbook").expect("valid pkg");

        let doc_a = DocumentId::parse("water-purification").expect("valid doc");
        let doc_b = DocumentId::parse("boiling-point").expect("valid doc");

        let list_1 = vec![
            SearchHit {
                document_id: doc_a.clone(),
                package_id: pkg_wiki.clone(),
                entry_path: "A/Water".into(),
                title: "Water purification".into(),
                snippet: "...filtration and chlorination...".into(),
                language: "en".into(),
                raw_score: 12.4,
                match_signals: vec!["title_match".into()],
            },
            SearchHit {
                document_id: doc_b.clone(),
                package_id: pkg_wiki,
                entry_path: "A/Boiling".into(),
                title: "Boiling point".into(),
                snippet: "...100 degrees Celsius...".into(),
                language: "en".into(),
                raw_score: 8.1,
                match_signals: vec!["body_match".into()],
            },
        ];

        let list_2 = vec![SearchHit {
            document_id: doc_a.clone(),
            package_id: pkg_med,
            entry_path: "med/water.md".into(),
            title: "Water purification".into(),
            snippet: "...field emergency disinfection...".into(),
            language: "en".into(),
            raw_score: 42.0,
            match_signals: vec!["concept_alias".into()],
        }];

        let fused = fuse_ranked_results(&[list_1, list_2], DEFAULT_RRF_K, 10);
        assert_eq!(fused.len(), 2);
        assert_eq!(fused[0].document_id, doc_a);
        assert_eq!(fused[0].contributing_indexes, 2);
        assert_eq!(fused[0].match_signals.len(), 2);
    }

    #[test]
    fn indexes_multilingual_packages_pauses_resumes_and_isolates_deletion() {
        let tmp_root = std::env::temp_dir().join("ark_hybrid_search_m2_test");
        let _ = fs::remove_dir_all(&tmp_root);
        let dir_en = tmp_root.join("pack_en");
        let dir_ru = tmp_root.join("pack_ru");
        let data_dir = tmp_root.join("ark_data");
        fs::create_dir_all(&dir_en).expect("create en dir");
        fs::create_dir_all(&dir_ru).expect("create ru dir");

        fs::write(
            dir_en.join("water.md"),
            "---\ntitle: Water Filtration\nlang: en\n---\n# Clean Water\nActivated charcoal filtering removes impurities and bacteria.",
        )
        .expect("write water.md");
        fs::write(
            dir_en.join("solar.md"),
            "---\ntitle: Solar Panels\nlang: en\n---\n# Photovoltaic Energy\nSilicon cells convert sunlight directly into electricity.",
        )
        .expect("write solar.md");
        fs::write(
            dir_ru.join("gravity.md"),
            "---\ntitle: Гравитация и орбиты\nlang: ru\n---\n# Закон тяготения\nГравитацией удерживаются планеты и спутники на орбитах.",
        )
        .expect("write gravity.md");

        let pkg_en = PackageId::parse("library.engineering.en").expect("valid pkg");
        let pkg_ru = PackageId::parse("library.physics.ru").expect("valid pkg");
        let reader_en = MarkdownPackageReader::open_path(pkg_en.clone(), &dir_en).expect("open en");
        let reader_ru = MarkdownPackageReader::open_path(pkg_ru.clone(), &dir_ru).expect("open ru");

        let mut coord = SearchCoordinator::open_persistent(&data_dir).expect("open coordinator");

        // Test pause after 1 batch of size 1, then resume cleanly!
        let batches = AtomicUsize::new(0);
        let paused = coord
            .index_package_incremental(&reader_en, 1, || {
                batches.fetch_add(1, Ordering::SeqCst) >= 1
            })
            .expect("first batch indexes then pauses");
        assert_eq!(paused.state, IndexBuildState::Paused);
        assert_eq!(paused.indexed_doc_count, 1);

        let finished_en = coord
            .index_package_incremental(&reader_en, 10, || false)
            .expect("resumes to completion");
        assert_eq!(finished_en.state, IndexBuildState::Ready);
        assert_eq!(finished_en.indexed_doc_count, 2);

        let finished_ru = coord
            .index_package_incremental(&reader_ru, 10, || false)
            .expect("indexes ru package");
        assert_eq!(finished_ru.state, IndexBuildState::Ready);
        assert_eq!(coord.catalog().document_count().expect("count"), 3);

        // 1. Body-text stemmed English search ("filter" matches "filtering" & "Filtration")
        let hits_en = coord
            .search(&SearchQuery {
                text: "charcoal filter".into(),
                mode: SearchMode::Hybrid,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 10,
            })
            .expect("search en");
        assert_eq!(hits_en.len(), 1);
        assert_eq!(hits_en[0].title, "Water Filtration");
        assert!(hits_en[0].snippet.contains("<b>"));

        // 2. Russian morphological stemming ("гравитация" matches "Гравитацией" in body + title!)
        let hits_ru = coord
            .search(&SearchQuery {
                text: "гравитация планеты".into(),
                mode: SearchMode::Lexical,
                package_filter: Vec::new(),
                languages: vec!["ru".into()],
                limit: 10,
            })
            .expect("search ru");
        assert_eq!(hits_ru.len(), 1);
        assert_eq!(hits_ru[0].package_id, pkg_ru);

        // 3. Fuzzy typo tolerance in Hybrid mode ("Soler" -> "Solar Panels")
        let hits_typo = coord
            .search(&SearchQuery {
                text: "Soler".into(),
                mode: SearchMode::Hybrid,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 10,
            })
            .expect("search typo");
        assert!(!hits_typo.is_empty());
        assert_eq!(hits_typo[0].title, "Solar Panels");

        // 4. Isolated deletion: removing `pkg_en` leaves `pkg_ru` immediately searchable without rebuild!
        coord
            .remove_package_index(&pkg_en)
            .expect("remove en package");
        assert_eq!(coord.catalog().document_count().expect("count"), 1);

        let hits_after_del = coord
            .search(&SearchQuery {
                text: "гравитация".into(),
                mode: SearchMode::Lexical,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 10,
            })
            .expect("ru still searchable");
        assert_eq!(hits_after_del.len(), 1);

        let _ = fs::remove_dir_all(&tmp_root);
    }
}
