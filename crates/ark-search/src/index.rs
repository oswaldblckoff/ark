use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use ark_formats::NormalizedDocument;
use ark_types::{ArkError, DocumentId, PackageId};
use tantivy::collector::TopDocs;
use tantivy::directory::MmapDirectory;
use tantivy::query::{
    BooleanQuery, BoostQuery, FuzzyTermQuery, Occur, PhraseQuery, Query, QueryParser, TermQuery,
};
use tantivy::schema::{
    Field, IndexRecordOption, STORED, STRING, Schema, TextFieldIndexing, TextOptions, Value,
};
use tantivy::tokenizer::{
    Language, LowerCaser, RemoveLongFilter, SimpleTokenizer, Stemmer, TextAnalyzer,
};
use tantivy::{Index, IndexReader, IndexWriter, ReloadPolicy, TantivyDocument, Term};

use crate::manifest::{ARK_ANALYZER_NAME, ArkIdxManifest};
use crate::{SearchHit, SearchMode, SearchQuery, parse_search_operators};

const WRITER_HEAP_BYTES: usize = 15_000_000;

#[derive(Clone, Copy)]
struct IndexFields {
    document_id: Field,
    entry_path: Field,
    title: Field,
    title_exact: Field,
    headings: Field,
    body: Field,
    preview: Field,
    language: Field,
}

/// Isolated per-package full-text index powered by Tantivy (`mmap` or RAM).
/// Supports Russian + English stemming, Unicode lowercasing, BM25, phrases, typos, and snippets.
pub struct PackageTextIndex {
    package_id: PackageId,
    disk_dir: Option<PathBuf>,
    index: Index,
    reader: IndexReader,
    fields: IndexFields,
}

impl fmt::Debug for PackageTextIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PackageTextIndex")
            .field("package_id", &self.package_id)
            .field("disk_dir", &self.disk_dir)
            .finish()
    }
}

impl PackageTextIndex {
    fn build_schema() -> (Schema, IndexFields) {
        let mut builder = Schema::builder();
        let text_indexing = TextFieldIndexing::default()
            .set_tokenizer(ARK_ANALYZER_NAME)
            .set_index_option(IndexRecordOption::WithFreqsAndPositions);
        let stored_text = TextOptions::default()
            .set_indexing_options(text_indexing.clone())
            .set_stored();
        let indexed_only_text = TextOptions::default().set_indexing_options(text_indexing);

        let document_id = builder.add_text_field("document_id", STRING | STORED);
        let entry_path = builder.add_text_field("entry_path", STRING | STORED);
        let title = builder.add_text_field("title", stored_text);
        let title_exact = builder.add_text_field("title_exact", STRING);
        let headings = builder.add_text_field("headings", indexed_only_text.clone());
        // Full body is indexed with positions for phrase/BM25/fuzzy search but NOT duplicated in
        // `.store`, shrinking `.arkidx` size by ~3-4x; a tiny 240-char `preview` serves snippets.
        let body = builder.add_text_field("body", indexed_only_text);
        let preview = builder.add_text_field("preview", STORED);
        let language = builder.add_text_field("language", STRING | STORED);

        (
            builder.build(),
            IndexFields {
                document_id,
                entry_path,
                title,
                title_exact,
                headings,
                body,
                preview,
                language,
            },
        )
    }

    fn register_analyzers(index: &Index) {
        // Cyrillic words are stemmed by the Russian snowball filter while Latin words pass through
        // to the English stemmer; Azerbaijani and other scripts remain cleanly Unicode-lowercased.
        let analyzer = TextAnalyzer::builder(SimpleTokenizer::default())
            .filter(RemoveLongFilter::limit(64))
            .filter(LowerCaser)
            .filter(Stemmer::new(Language::Russian))
            .filter(Stemmer::new(Language::English))
            .build();
        index.tokenizers().register(ARK_ANALYZER_NAME, analyzer);
    }

    pub fn open_in_memory(package_id: PackageId) -> Result<Self, ArkError> {
        let (schema, fields) = Self::build_schema();
        let index = Index::create_in_ram(schema);
        Self::register_analyzers(&index);
        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()
            .map_err(|e| ArkError::IndexFailure(format!("tantivy reader init failed: {e}")))?;

        Ok(Self {
            package_id,
            disk_dir: None,
            index,
            reader,
            fields,
        })
    }

    /// Opens an existing `.arkidx` directory on disk or initializes a fresh one cleanly.
    pub fn open_or_create_dir(
        package_id: PackageId,
        arkidx_dir: impl AsRef<Path>,
    ) -> Result<Self, ArkError> {
        let root_dir = arkidx_dir.as_ref().to_path_buf();
        let tantivy_dir = ArkIdxManifest::tantivy_dir(&root_dir);
        fs::create_dir_all(&tantivy_dir)?;

        let (schema, fields) = Self::build_schema();
        let mmap_dir = MmapDirectory::open(&tantivy_dir)
            .map_err(|e| ArkError::IndexFailure(format!("mmap directory open failed: {e}")))?;
        let index = Index::open_or_create(mmap_dir, schema)
            .map_err(|e| ArkError::IndexFailure(format!("tantivy open_or_create failed: {e}")))?;
        Self::register_analyzers(&index);

        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()
            .map_err(|e| ArkError::IndexFailure(format!("tantivy reader init failed: {e}")))?;

        Ok(Self {
            package_id,
            disk_dir: Some(root_dir),
            index,
            reader,
            fields,
        })
    }

    pub fn package_id(&self) -> &PackageId {
        &self.package_id
    }

    pub fn disk_dir(&self) -> Option<&Path> {
        self.disk_dir.as_deref()
    }

    pub fn writer(&self) -> Result<IndexWriter, ArkError> {
        self.index
            .writer_with_num_threads(1, WRITER_HEAP_BYTES)
            .map_err(|e| ArkError::IndexFailure(format!("tantivy writer creation failed: {e}")))
    }

    pub fn reload(&self) -> Result<(), ArkError> {
        self.reader
            .reload()
            .map_err(|e| ArkError::IndexFailure(format!("tantivy reader reload failed: {e}")))
    }

    /// Indexes or replaces a single `NormalizedDocument` inside the provided `IndexWriter`.
    pub fn add_normalized_document(&self, writer: &IndexWriter, doc: &NormalizedDocument) {
        self.add_normalized_document_fast(writer, doc, false);
    }

    /// Indexes a single `NormalizedDocument`, optionally skipping the `delete_term` lookup
    /// during append-only initial indexing to avoid unnecessary tombstone overhead.
    pub fn add_normalized_document_fast(
        &self,
        writer: &IndexWriter,
        doc: &NormalizedDocument,
        skip_delete: bool,
    ) {
        if !skip_delete {
            let doc_id_term =
                Term::from_field_text(self.fields.document_id, doc.document_id.as_str());
            writer.delete_term(doc_id_term);
        }

        let plain_body = strip_html_to_plain_text(&doc.safe_html);
        let preview_text = make_compact_preview(&plain_body, 240);
        let headings_joined = doc
            .outline
            .iter()
            .map(|h| h.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let lang = doc
            .provenance
            .language
            .as_deref()
            .unwrap_or("und")
            .to_ascii_lowercase();
        let title_lower = doc.title.trim().to_lowercase();

        let mut tdoc = TantivyDocument::default();
        tdoc.add_text(self.fields.document_id, doc.document_id.as_str());
        tdoc.add_text(self.fields.entry_path, &doc.entry_path);
        tdoc.add_text(self.fields.title, &doc.title);
        tdoc.add_text(self.fields.title_exact, &title_lower);
        tdoc.add_text(self.fields.headings, &headings_joined);
        tdoc.add_text(self.fields.body, &plain_body);
        tdoc.add_text(self.fields.preview, &preview_text);
        tdoc.add_text(self.fields.language, &lang);

        let _ = writer.add_document(tdoc);
    }

    pub fn search(&self, request: &SearchQuery) -> Result<Vec<SearchHit>, ArkError> {
        let raw_q = request.text.trim();
        if raw_q.is_empty() || request.limit == 0 {
            return Ok(Vec::new());
        }

        let parsed = parse_search_operators(raw_q);
        if parsed.positive_terms.is_empty() && parsed.phrases.is_empty() {
            return Ok(Vec::new());
        }

        let searcher = self.reader.searcher();
        let (query, mut base_signals) = self.compile_query(&parsed, request.mode);

        // Over-fetch slightly in case post-filtering by language trims results.
        let fetch_limit = (request.limit.saturating_mul(3)).clamp(10, 500);
        let top_docs = searcher
            .search(&query, &TopDocs::with_limit(fetch_limit).order_by_score())
            .map_err(|e| ArkError::IndexFailure(format!("tantivy search failed: {e}")))?;

        if base_signals.is_empty() {
            base_signals.push("bm25_lexical".to_owned());
        }

        let mut lang_filters: Vec<String> = request
            .languages
            .iter()
            .map(|l| l.to_ascii_lowercase())
            .collect();
        for l in &parsed.language_hints {
            if !lang_filters.contains(l) {
                lang_filters.push(l.clone());
            }
        }

        let clean_lower = parsed.clean_text.to_lowercase();
        let mut hits = Vec::new();
        for (score, doc_addr) in top_docs {
            let retrieved: TantivyDocument = searcher
                .doc(doc_addr)
                .map_err(|e| ArkError::IndexFailure(format!("doc retrieval failed: {e}")))?;

            let language = Self::field_str(&retrieved, self.fields.language).unwrap_or("und");
            if !lang_filters.is_empty() && !lang_filters.iter().any(|f| f == language) {
                continue;
            }

            let Some(raw_doc_id) = Self::field_str(&retrieved, self.fields.document_id) else {
                continue;
            };
            let Ok(document_id) = DocumentId::parse(raw_doc_id) else {
                continue;
            };
            let entry_path = Self::field_str(&retrieved, self.fields.entry_path)
                .unwrap_or("")
                .to_owned();
            let title = Self::field_str(&retrieved, self.fields.title)
                .unwrap_or(&entry_path)
                .to_owned();

            let raw_preview = Self::field_str(&retrieved, self.fields.preview).unwrap_or("");
            let snippet =
                highlight_preview_snippet(raw_preview, &parsed.positive_terms, &parsed.phrases);

            let mut signals = base_signals.clone();
            if title.to_lowercase() == clean_lower && !signals.iter().any(|s| s == "exact_title") {
                signals.insert(0, "exact_title".to_owned());
            }

            hits.push(SearchHit {
                document_id,
                package_id: self.package_id.clone(),
                entry_path,
                title,
                snippet,
                language: language.to_owned(),
                raw_score: score,
                match_signals: signals,
            });

            if hits.len() >= request.limit {
                break;
            }
        }

        Ok(hits)
    }

    fn field_str(doc: &TantivyDocument, field: Field) -> Option<&str> {
        doc.get_first(field).and_then(|v| v.as_str())
    }

    fn analyze_tokens(&self, text: &str) -> Vec<String> {
        let mut tokens = Vec::new();
        if let Some(mut analyzer) = self.index.tokenizers().get(ARK_ANALYZER_NAME) {
            let mut stream = analyzer.token_stream(text);
            while stream.advance() {
                tokens.push(stream.token().text.clone());
            }
        }
        tokens
    }

    fn phrase_union_query(&self, phrase: &str) -> Option<Box<dyn Query>> {
        let tokens = self.analyze_tokens(phrase);
        if tokens.len() >= 2 {
            let title_terms: Vec<Term> = tokens
                .iter()
                .map(|t| Term::from_field_text(self.fields.title, t))
                .collect();
            let body_terms: Vec<Term> = tokens
                .iter()
                .map(|t| Term::from_field_text(self.fields.body, t))
                .collect();
            Some(Box::new(BooleanQuery::new(vec![
                (
                    Occur::Should,
                    Box::new(BoostQuery::new(
                        Box::new(PhraseQuery::new(title_terms)),
                        3.0,
                    )),
                ),
                (Occur::Should, Box::new(PhraseQuery::new(body_terms))),
            ])))
        } else {
            tokens.first().map(|single| {
                Box::new(BooleanQuery::new(vec![
                    (
                        Occur::Should,
                        Box::new(BoostQuery::new(
                            Box::new(TermQuery::new(
                                Term::from_field_text(self.fields.title, single),
                                IndexRecordOption::WithFreqs,
                            )),
                            3.0,
                        )),
                    ),
                    (
                        Occur::Should,
                        Box::new(TermQuery::new(
                            Term::from_field_text(self.fields.body, single),
                            IndexRecordOption::WithFreqs,
                        )),
                    ),
                ])) as Box<dyn Query>
            })
        }
    }

    fn compile_query(
        &self,
        parsed: &crate::ParsedSearchQuery,
        mode: SearchMode,
    ) -> (Box<dyn Query>, Vec<String>) {
        let mut root_clauses: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        let mut signals = Vec::new();

        // 1. Required exact phrases (`"..."`)
        for phrase in &parsed.phrases {
            if let Some(pq) = self.phrase_union_query(phrase) {
                root_clauses.push((Occur::Must, pq));
                if !signals.iter().any(|s| s == "exact_phrase") {
                    signals.push("exact_phrase".to_owned());
                }
            }
        }

        // 2. Positive lexical/fuzzy terms
        if !parsed.positive_terms.is_empty() {
            let positive_joined = parsed.positive_terms.join(" ");
            let lower_clean = parsed.clean_text.to_lowercase();
            let exact_title_term = Term::from_field_text(self.fields.title_exact, &lower_clean);

            if mode == SearchMode::Exact {
                let mut exact_union: Vec<(Occur, Box<dyn Query>)> = vec![(
                    Occur::Should,
                    Box::new(TermQuery::new(exact_title_term, IndexRecordOption::Basic)),
                )];
                if let Some(pq) = self.phrase_union_query(&positive_joined) {
                    exact_union.push((Occur::Should, pq));
                }
                root_clauses.push((Occur::Must, Box::new(BooleanQuery::new(exact_union))));
                signals.push("exact_lookup".to_owned());
            } else {
                let mut parser = QueryParser::for_index(
                    &self.index,
                    vec![self.fields.title, self.fields.headings, self.fields.body],
                );
                parser.set_field_boost(self.fields.title, 4.0);
                parser.set_field_boost(self.fields.headings, 2.0);
                parser.set_field_boost(self.fields.body, 1.0);

                let (lexical_query, _) = parser.parse_query_lenient(&positive_joined);
                let mut pos_union: Vec<(Occur, Box<dyn Query>)> = vec![
                    (Occur::Should, lexical_query),
                    (
                        Occur::Should,
                        Box::new(BoostQuery::new(
                            Box::new(TermQuery::new(exact_title_term, IndexRecordOption::Basic)),
                            5.0,
                        )),
                    ),
                ];
                signals.push("bm25_lexical".to_owned());

                // Upgraded Hybrid fuzzy typo tolerance: distance 2 for 7+ char words on titles,
                // distance 1 on bodies and 4..=6 char words, matching both raw lowercase & stemmed tokens.
                if mode == SearchMode::Hybrid {
                    let mut added_fuzzy = false;
                    for word in parsed.positive_terms.iter().take(4) {
                        let clean: String = word
                            .to_lowercase()
                            .chars()
                            .filter(|c| c.is_alphanumeric())
                            .collect();
                        let char_len = clean.chars().count();
                        if char_len < 4 {
                            continue;
                        }
                        let title_dist: u8 = if char_len >= 7 { 2 } else { 1 };
                        let mut variants = vec![clean.clone()];
                        for stemmed in self.analyze_tokens(&clean) {
                            if stemmed.chars().count() >= 4 && !variants.contains(&stemmed) {
                                variants.push(stemmed);
                            }
                        }
                        for variant in variants {
                            let t_title = Term::from_field_text(self.fields.title, &variant);
                            pos_union.push((
                                Occur::Should,
                                Box::new(BoostQuery::new(
                                    Box::new(FuzzyTermQuery::new(t_title, title_dist, true)),
                                    2.5,
                                )),
                            ));
                            let t_body = Term::from_field_text(self.fields.body, &variant);
                            pos_union.push((
                                Occur::Should,
                                Box::new(BoostQuery::new(
                                    Box::new(FuzzyTermQuery::new(t_body, 1, true)),
                                    0.8,
                                )),
                            ));
                            added_fuzzy = true;
                        }
                    }
                    if added_fuzzy {
                        signals.push("fuzzy_hybrid".to_owned());
                    }
                }
                root_clauses.push((Occur::Must, Box::new(BooleanQuery::new(pos_union))));
            }
        }

        // 3. Exclusions (`-term`, `-"excluded phrase"`)
        for excl in &parsed.excluded_terms {
            let tokens = self.analyze_tokens(excl);
            let terms = if tokens.is_empty() {
                vec![excl.clone()]
            } else {
                tokens
            };
            for tok in terms {
                root_clauses.push((
                    Occur::MustNot,
                    Box::new(TermQuery::new(
                        Term::from_field_text(self.fields.title, &tok),
                        IndexRecordOption::Basic,
                    )),
                ));
                root_clauses.push((
                    Occur::MustNot,
                    Box::new(TermQuery::new(
                        Term::from_field_text(self.fields.body, &tok),
                        IndexRecordOption::Basic,
                    )),
                ));
            }
            if !signals.iter().any(|s| s == "excluded_filter") {
                signals.push("excluded_filter".to_owned());
            }
        }
        for excl_phrase in &parsed.excluded_phrases {
            if let Some(pq) = self.phrase_union_query(excl_phrase) {
                root_clauses.push((Occur::MustNot, pq));
                if !signals.iter().any(|s| s == "excluded_filter") {
                    signals.push("excluded_filter".to_owned());
                }
            }
        }

        (Box::new(BooleanQuery::new(root_clauses)), signals)
    }
}

/// Truncates plain text cleanly to `max_chars` characters, appending an ellipsis if shortened.
pub fn make_compact_preview(plain: &str, max_chars: usize) -> String {
    let trimmed = plain.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_owned();
    }
    let prefix: String = trimmed.chars().take(max_chars).collect();
    if let Some((clean_cut, _)) = prefix.rsplit_once(' ')
        && clean_cut.chars().count() >= max_chars / 2
    {
        format!("{clean_cut}…")
    } else {
        format!("{prefix}…")
    }
}

fn escape_html_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

/// HTML-escapes the compact stored preview and wraps matching query words/stems in `<b>...</b>`.
pub fn highlight_preview_snippet(
    preview: &str,
    positive_terms: &[String],
    phrases: &[String],
) -> String {
    if preview.is_empty() {
        return String::new();
    }
    let mut needles: Vec<String> = Vec::new();
    for src in positive_terms.iter().chain(phrases.iter()) {
        for raw_w in src.split_whitespace() {
            let clean: String = raw_w
                .to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect();
            let len = clean.chars().count();
            if len >= 3 && !needles.contains(&clean) {
                needles.push(clean.clone());
            }
            if len >= 5 {
                let stem_prefix: String = clean.chars().take(len - 2).collect();
                if stem_prefix.chars().count() >= 4 && !needles.contains(&stem_prefix) {
                    needles.push(stem_prefix);
                }
            }
        }
    }

    if needles.is_empty() {
        return escape_html_text(preview);
    }

    let mut out = String::with_capacity(preview.len() + 32);
    let mut chars = preview.char_indices().peekable();
    while let Some((start, ch)) = chars.peek().copied() {
        if ch.is_alphanumeric() {
            let mut end = start + ch.len_utf8();
            chars.next();
            while let Some((idx, c)) = chars.peek().copied() {
                if c.is_alphanumeric() {
                    end = idx + c.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
            let word = &preview[start..end];
            let word_low = word.to_lowercase();
            let matched = needles
                .iter()
                .any(|n| word_low == *n || (n.chars().count() >= 4 && word_low.starts_with(n)));
            if matched {
                out.push_str("<b>");
                out.push_str(&escape_html_text(word));
                out.push_str("</b>");
            } else {
                out.push_str(&escape_html_text(word));
            }
        } else {
            chars.next();
            match ch {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                _ => out.push(ch),
            }
        }
    }
    out
}

/// Extracts clean whitespace-collapsed plain text from already sanitized HTML.
pub fn strip_html_to_plain_text(safe_html: &str) -> String {
    if !safe_html.contains('<') {
        return safe_html.trim().to_owned();
    }
    let mut plain = String::with_capacity(safe_html.len());
    let mut inside_tag = false;
    let mut prev_space = true;

    for ch in safe_html.chars() {
        if ch == '<' {
            inside_tag = true;
            if !prev_space {
                plain.push(' ');
                prev_space = true;
            }
            continue;
        }
        if ch == '>' {
            inside_tag = false;
            continue;
        }
        if inside_tag {
            continue;
        }
        if ch.is_whitespace() {
            if !prev_space {
                plain.push(' ');
                prev_space = true;
            }
        } else {
            plain.push(ch);
            prev_space = false;
        }
    }
    plain.trim().to_owned()
}
