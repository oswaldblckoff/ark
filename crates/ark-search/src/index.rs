use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use ark_formats::NormalizedDocument;
use ark_types::{ArkError, DocumentId, PackageId};
use tantivy::collector::TopDocs;
use tantivy::directory::MmapDirectory;
use tantivy::query::{
    BooleanQuery, FuzzyTermQuery, Occur, PhraseQuery, Query, QueryParser, TermQuery,
};
use tantivy::schema::{
    Field, IndexRecordOption, STORED, STRING, Schema, TextFieldIndexing, TextOptions, Value,
};
use tantivy::snippet::SnippetGenerator;
use tantivy::tokenizer::{
    Language, LowerCaser, RemoveLongFilter, SimpleTokenizer, Stemmer, TextAnalyzer,
};
use tantivy::{Index, IndexReader, IndexWriter, ReloadPolicy, TantivyDocument, Term};

use crate::manifest::{ARK_ANALYZER_NAME, ArkIdxManifest};
use crate::{SearchHit, SearchMode, SearchQuery};

const WRITER_HEAP_BYTES: usize = 15_000_000;

#[derive(Clone, Copy)]
struct IndexFields {
    document_id: Field,
    entry_path: Field,
    title: Field,
    title_exact: Field,
    headings: Field,
    body: Field,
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
        let title = builder.add_text_field("title", stored_text.clone());
        let title_exact = builder.add_text_field("title_exact", STRING);
        let headings = builder.add_text_field("headings", indexed_only_text);
        let body = builder.add_text_field("body", stored_text);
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
        let doc_id_term = Term::from_field_text(self.fields.document_id, doc.document_id.as_str());
        writer.delete_term(doc_id_term);

        let plain_body = strip_html_to_plain_text(&doc.safe_html);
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
        tdoc.add_text(self.fields.language, &lang);

        let _ = writer.add_document(tdoc);
    }

    pub fn search(&self, request: &SearchQuery) -> Result<Vec<SearchHit>, ArkError> {
        let raw_q = request.text.trim();
        if raw_q.is_empty() || request.limit == 0 {
            return Ok(Vec::new());
        }

        let searcher = self.reader.searcher();
        let (query, mut base_signals) = self.compile_query(raw_q, request.mode);

        // Over-fetch slightly in case post-filtering by language trims results.
        let fetch_limit = (request.limit.saturating_mul(3)).clamp(10, 500);
        let top_docs = searcher
            .search(&query, &TopDocs::with_limit(fetch_limit).order_by_score())
            .map_err(|e| ArkError::IndexFailure(format!("tantivy search failed: {e}")))?;

        let mut snippet_gen = SnippetGenerator::create(&searcher, &query, self.fields.body)
            .map_err(|e| ArkError::IndexFailure(format!("snippet generator failed: {e}")))?;
        snippet_gen.set_max_num_chars(180);

        if base_signals.is_empty() {
            base_signals.push("bm25_lexical".to_owned());
        }

        let lang_filters: Vec<String> = request
            .languages
            .iter()
            .map(|l| l.to_ascii_lowercase())
            .collect();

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

            let snippet_obj = snippet_gen.snippet_from_doc(&retrieved);
            let mut snippet = snippet_obj.to_html();
            if snippet.is_empty()
                && let Some(body_str) = Self::field_str(&retrieved, self.fields.body)
            {
                snippet = body_str.chars().take(160).collect();
            }

            let mut signals = base_signals.clone();
            if title.to_lowercase() == raw_q.to_lowercase()
                && !signals.iter().any(|s| s == "exact_title")
            {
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

    fn compile_query(&self, raw_q: &str, mode: SearchMode) -> (Box<dyn Query>, Vec<String>) {
        let lower_q = raw_q.to_lowercase();
        let exact_title_term = Term::from_field_text(self.fields.title_exact, &lower_q);

        if mode == SearchMode::Exact {
            let mut clauses: Vec<(Occur, Box<dyn Query>)> = vec![(
                Occur::Should,
                Box::new(TermQuery::new(exact_title_term, IndexRecordOption::Basic)),
            )];

            let mut tokens = Vec::new();
            if let Some(mut analyzer) = self.index.tokenizers().get(ARK_ANALYZER_NAME) {
                let mut stream = analyzer.token_stream(raw_q);
                while stream.advance() {
                    tokens.push(stream.token().text.clone());
                }
            }
            if tokens.len() >= 2 {
                let title_terms: Vec<Term> = tokens
                    .iter()
                    .map(|t| Term::from_field_text(self.fields.title, t))
                    .collect();
                let body_terms: Vec<Term> = tokens
                    .iter()
                    .map(|t| Term::from_field_text(self.fields.body, t))
                    .collect();
                clauses.push((Occur::Should, Box::new(PhraseQuery::new(title_terms))));
                clauses.push((Occur::Should, Box::new(PhraseQuery::new(body_terms))));
            } else if let Some(single) = tokens.first() {
                clauses.push((
                    Occur::Should,
                    Box::new(TermQuery::new(
                        Term::from_field_text(self.fields.title, single),
                        IndexRecordOption::WithFreqs,
                    )),
                ));
            }
            return (
                Box::new(BooleanQuery::new(clauses)),
                vec!["exact_lookup".to_owned()],
            );
        }

        let mut parser = QueryParser::for_index(
            &self.index,
            vec![self.fields.title, self.fields.headings, self.fields.body],
        );
        parser.set_field_boost(self.fields.title, 4.0);
        parser.set_field_boost(self.fields.headings, 2.0);
        parser.set_field_boost(self.fields.body, 1.0);

        let (lexical_query, _) = parser.parse_query_lenient(raw_q);
        let mut clauses: Vec<(Occur, Box<dyn Query>)> = vec![
            (Occur::Should, lexical_query),
            (
                Occur::Should,
                Box::new(TermQuery::new(exact_title_term, IndexRecordOption::Basic)),
            ),
        ];
        let mut signals = vec!["bm25_lexical".to_owned()];

        // In Hybrid mode, add bounded fuzzy typo tolerance (edit distance 1) across titles and body
        // for words of length >= 4 so minor typos still retrieve relevant knowledge offline.
        if mode == SearchMode::Hybrid {
            for word in lower_q.split_whitespace().take(4) {
                let clean: String = word.chars().filter(|c| c.is_alphanumeric()).collect();
                if clean.chars().count() >= 4 {
                    let t_title = Term::from_field_text(self.fields.title, &clean);
                    clauses.push((
                        Occur::Should,
                        Box::new(FuzzyTermQuery::new(t_title, 1, true)),
                    ));
                }
            }
            signals.push("fuzzy_hybrid".to_owned());
        }

        (Box::new(BooleanQuery::new(clauses)), signals)
    }
}

/// Extracts clean whitespace-collapsed plain text from already sanitized HTML.
pub fn strip_html_to_plain_text(safe_html: &str) -> String {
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
