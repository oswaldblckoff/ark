use std::collections::HashMap;

use ark_types::{DocumentId, PackageId};
use serde::{Deserialize, Serialize};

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
                title: "Water purification".into(),
                snippet: "...filtration and chlorination...".into(),
                language: "en".into(),
                raw_score: 12.4,
                match_signals: vec!["title_match".into()],
            },
            SearchHit {
                document_id: doc_b.clone(),
                package_id: pkg_wiki,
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
}
