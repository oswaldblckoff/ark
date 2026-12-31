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

/// Parsed offline search operators extracted cleanly without regex overhead:
/// - `"exact phrase"` -> `phrases`
/// - `-"excluded phrase"` -> `excluded_phrases`
/// - `-word` -> `excluded_terms`
/// - `pkg:<slug>` / `in:<slug>` -> `package_hints`
/// - `lang:<code>` -> `language_hints`
/// - `#tag` -> positive term (stripped `#`)
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedSearchQuery {
    pub positive_terms: Vec<String>,
    pub phrases: Vec<String>,
    pub excluded_terms: Vec<String>,
    pub excluded_phrases: Vec<String>,
    pub package_hints: Vec<String>,
    pub language_hints: Vec<String>,
    /// Joined positive terms and phrases, suitable for `O(log N)` archive title lookups.
    pub clean_text: String,
}

/// Parses structured search operators (`"phrase"`, `-"phrase"`, `-term`, `pkg:`, `in:`, `lang:`, `#tag`).
pub fn parse_search_operators(raw: &str) -> ParsedSearchQuery {
    let mut parsed = ParsedSearchQuery::default();
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;

    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }

        // Negated quoted phrase: `-"exact phrase"`
        if chars[i] == '-' && i + 1 < chars.len() && chars[i + 1] == '"' {
            i += 2;
            let start = i;
            while i < chars.len() && chars[i] != '"' {
                i += 1;
            }
            let phrase: String = chars[start..i].iter().collect::<String>().trim().to_owned();
            if i < chars.len() && chars[i] == '"' {
                i += 1;
            }
            if !phrase.is_empty() {
                parsed.excluded_phrases.push(phrase);
            }
            continue;
        }

        // Positive quoted phrase: `"exact phrase"`
        if chars[i] == '"' {
            i += 1;
            let start = i;
            while i < chars.len() && chars[i] != '"' {
                i += 1;
            }
            let phrase: String = chars[start..i].iter().collect::<String>().trim().to_owned();
            if i < chars.len() && chars[i] == '"' {
                i += 1;
            }
            if !phrase.is_empty() {
                parsed.phrases.push(phrase);
            }
            continue;
        }

        let start = i;
        while i < chars.len() && !chars[i].is_whitespace() {
            i += 1;
        }
        let token: String = chars[start..i].iter().collect();
        if token.is_empty() {
            continue;
        }

        let lower = token.to_lowercase();
        if let Some(slug) = lower
            .strip_prefix("pkg:")
            .or_else(|| lower.strip_prefix("in:"))
        {
            let clean = slug.trim().to_owned();
            if !clean.is_empty() && !parsed.package_hints.contains(&clean) {
                parsed.package_hints.push(clean);
            }
        } else if let Some(lang) = lower.strip_prefix("lang:") {
            let clean = lang.trim().to_owned();
            if !clean.is_empty() && !parsed.language_hints.contains(&clean) {
                parsed.language_hints.push(clean);
            }
        } else if let Some(neg) = token.strip_prefix('-') {
            let clean = neg.trim_matches(|c: char| !c.is_alphanumeric() && c != '_');
            if !clean.is_empty() {
                parsed.excluded_terms.push(clean.to_lowercase());
            }
        } else if let Some(tag) = token.strip_prefix('#') {
            let clean = tag.trim();
            if !clean.is_empty() {
                parsed.positive_terms.push(clean.to_owned());
            }
        } else {
            parsed.positive_terms.push(token);
        }
    }

    let mut parts = Vec::with_capacity(parsed.positive_terms.len() + parsed.phrases.len());
    parts.extend(parsed.positive_terms.iter().cloned());
    parts.extend(parsed.phrases.iter().cloned());
    parsed.clean_text = parts.join(" ");
    parsed
}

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

    use ark_formats::{MarkdownPackageReader, PackageReader};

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

    #[test]
    fn operators_parse_phrases_exclusions_packages_and_languages() {
        let parsed = parse_search_operators(
            r#""clean water" charcoal -boiling -"salt ocean" pkg:wiki in:med lang:ru #survival"#,
        );
        assert_eq!(parsed.phrases, vec!["clean water"]);
        assert_eq!(parsed.excluded_phrases, vec!["salt ocean"]);
        assert_eq!(parsed.excluded_terms, vec!["boiling"]);
        assert_eq!(parsed.package_hints, vec!["wiki", "med"]);
        assert_eq!(parsed.language_hints, vec!["ru"]);
        assert_eq!(parsed.positive_terms, vec!["charcoal", "survival"]);
        assert_eq!(parsed.clean_text, "charcoal survival clean water");
    }

    #[test]
    fn hybrid_search_recovers_typos_and_enforces_phrase_exclusion_and_pkg_operators() {
        let tmp_root = std::env::temp_dir().join("ark_search_v030_operators_test");
        let _ = fs::remove_dir_all(&tmp_root);
        let dir_wiki = tmp_root.join("wiki");
        let dir_med = tmp_root.join("med");
        fs::create_dir_all(&dir_wiki).expect("create wiki dir");
        fs::create_dir_all(&dir_med).expect("create med dir");

        fs::write(
            dir_wiki.join("water.md"),
            "---\ntitle: Water Filtration\nlang: en\n---\nActivated charcoal filter removes river silt cleanly.",
        )
        .expect("write wiki water");
        fs::write(
            dir_wiki.join("boil.md"),
            "---\ntitle: Emergency Water Boiling\nlang: en\n---\nBoiling water kills pathogens in field camps.",
        )
        .expect("write wiki boil");
        fs::write(
            dir_med.join("trauma.md"),
            "---\ntitle: Field Tourniquet Protocol\nlang: en\n---\nRapid water cleanup and direct pressure control bleeding.",
        )
        .expect("write med trauma");
        fs::write(
            dir_med.join("gravity_ru.md"),
            "---\ntitle: Гравитация планет\nlang: ru\n---\nЗакон всемирного тяготения удерживает спутники.",
        )
        .expect("write med ru");

        let pkg_wiki = PackageId::parse("ark.wiki.en").expect("wiki id");
        let pkg_med = PackageId::parse("ark.med.guide").expect("med id");
        let reader_wiki =
            MarkdownPackageReader::open_path(pkg_wiki.clone(), &dir_wiki).expect("r1");
        let reader_med = MarkdownPackageReader::open_path(pkg_med.clone(), &dir_med).expect("r2");

        let mut coord = SearchCoordinator::new_in_memory().expect("in-mem coord");
        coord
            .index_package_incremental(&reader_wiki, 50, || false)
            .expect("index wiki");
        coord
            .index_package_incremental(&reader_med, 50, || false)
            .expect("index med");

        // 1. Exact phrase + exclusion (`"charcoal filter"` exists, `-boiling` removes boil doc)
        let exact_hits = coord
            .search(&SearchQuery {
                text: r#"water -boiling "charcoal filter""#.into(),
                mode: SearchMode::Hybrid,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 10,
            })
            .expect("phrase + exclude search");
        assert_eq!(exact_hits.len(), 1);
        assert_eq!(exact_hits[0].title, "Water Filtration");

        // 2. Package operator (`pkg:med`) across parallel fan-out
        let pkg_hits = coord
            .search(&SearchQuery {
                text: "water pkg:med".into(),
                mode: SearchMode::Hybrid,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 10,
            })
            .expect("pkg filter search");
        assert_eq!(pkg_hits.len(), 1);
        assert_eq!(pkg_hits[0].package_id, pkg_med);

        // 3. Edit-distance 2 typo on 7+ char English title ("Filtraton" -> stem "filtrat" dist 2)
        let en_typo = coord
            .search(&SearchQuery {
                text: "Filtraton".into(),
                mode: SearchMode::Hybrid,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 10,
            })
            .expect("en fuzzy");
        assert!(!en_typo.is_empty());
        assert_eq!(en_typo[0].title, "Water Filtration");

        // 4. Russian typo tolerance + lang operator ("гравитоця" -> "Гравитация планет")
        let ru_typo = coord
            .search(&SearchQuery {
                text: "гравитоця lang:ru".into(),
                mode: SearchMode::Hybrid,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 10,
            })
            .expect("ru fuzzy");
        assert!(!ru_typo.is_empty());
        assert_eq!(ru_typo[0].title, "Гравитация планет");

        let _ = fs::remove_dir_all(&tmp_root);
    }

    #[test]
    fn reusable_session_accumulates_and_flushes_on_demand_and_completion() {
        let tmp_root = std::env::temp_dir().join("ark_search_v031_session_flush_test");
        let _ = fs::remove_dir_all(&tmp_root);
        fs::create_dir_all(&tmp_root).expect("create dir");
        fs::write(tmp_root.join("a.md"), "# Alpha\nFirst reusable batch doc.").expect("write a");
        fs::write(tmp_root.join("b.md"), "# Beta\nSecond reusable batch doc.").expect("write b");

        let pkg = PackageId::parse("ark.session.test").expect("pkg id");
        let reader = MarkdownPackageReader::open_path(pkg.clone(), &tmp_root).expect("open md");
        let mut coord = SearchCoordinator::new_in_memory().expect("coord");

        let (batch1, s1) = reader.read_searchable_batch(0, 1).expect("batch1");
        let p1 = coord
            .commit_prepared_batch(reader.metadata(), &batch1, s1)
            .expect("commit1");
        assert_eq!(p1.state, IndexBuildState::Building);
        assert_eq!(p1.indexed_doc_count, 1);

        // Explicit flush commits uncommitted docs and makes them searchable immediately.
        coord.flush_active_session().expect("manual flush");
        let mid_hits = coord
            .search(&SearchQuery {
                text: "reusable".into(),
                mode: SearchMode::Lexical,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 10,
            })
            .expect("mid search");
        assert_eq!(mid_hits.len(), 1);

        let (batch2, s2) = reader.read_searchable_batch(1, 1).expect("batch2");
        let p2 = coord
            .commit_prepared_batch(reader.metadata(), &batch2, s2)
            .expect("commit2");
        assert_eq!(p2.state, IndexBuildState::Ready);
        assert_eq!(p2.indexed_doc_count, 2);

        let final_hits = coord
            .search(&SearchQuery {
                text: "reusable".into(),
                mode: SearchMode::Lexical,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 10,
            })
            .expect("final search");
        assert_eq!(final_hits.len(), 2);

        let _ = fs::remove_dir_all(&tmp_root);
    }

    #[test]
    fn compact_v2_schema_evicts_obsolete_v1_index_and_clears_cleanly() {
        let tmp_root = std::env::temp_dir().join("ark_search_v032_compact_evict_test");
        let _ = fs::remove_dir_all(&tmp_root);
        let old_dir = tmp_root.join("indexes").join("legacy.v1.arkidx");
        fs::create_dir_all(old_dir.join("tantivy")).expect("mkdir old");
        fs::write(old_dir.join("tantivy").join("big.store"), vec![1u8; 2048]).expect("write store");
        fs::write(
            old_dir.join(ARKIDX_MANIFEST_FILE),
            r#"{"schema_version":1,"package_id":"ark:pkg:legacy.v1","engine":"tantivy-0.27","analyzer_profile":"ark_multilingual_v1","state":"ready","indexed_doc_count":1,"total_entries":1,"next_resume_offset":1,"source_archive_bytes":100}"#,
        )
        .expect("write v1 manifest");

        let mut coord = SearchCoordinator::open_persistent(&tmp_root).expect("open coord");
        assert!(
            !old_dir.exists(),
            "obsolete v1 .arkidx directory must be evicted on open"
        );
        assert_eq!(coord.indexed_package_count(), 0);

        // Index a fresh v2 package and verify clear_all_indexes frees disk space cleanly.
        let src_dir = tmp_root.join("docs");
        fs::create_dir_all(&src_dir).expect("mkdir docs");
        fs::write(src_dir.join("note.md"), "# Water\nClean drinking water.").expect("write doc");
        let pkg = PackageId::parse("ark.v2.compact").expect("pkg");
        let reader = MarkdownPackageReader::open_path(pkg, &src_dir).expect("open md");
        coord
            .index_package_incremental(&reader, 10, || false)
            .expect("index v2");
        assert_eq!(coord.indexed_package_count(), 1);

        let (freed, removed) = coord.clear_all_indexes().expect("clear all");
        assert_eq!(removed, 1);
        assert!(freed > 0);
        assert_eq!(coord.indexed_package_count(), 0);

        let _ = fs::remove_dir_all(&tmp_root);
    }
}
