use std::fmt;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use ark_types::{ArkError, LEARN_SQLITE_SCHEMA_VERSION, PackageId};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::courses::{
    CourseDetailView, CourseProgressSummary, LessonProgressEntry, OfflineCourseManifest,
    QuizGradeReport,
};
use crate::fsrs::{CardMemoryState, ReviewRating, schedule_fsrs_review};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlashcardRecord {
    pub card_id: i64,
    pub deck_name: String,
    pub front_prompt: String,
    pub back_answer: String,
    pub source_package_id: Option<PackageId>,
    pub source_entry_path: Option<String>,
    pub source_quote: Option<String>,
    pub memory: CardMemoryState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckStats {
    pub total_cards: u64,
    pub due_cards: u64,
    pub mastered_cards: u64,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Persistent SQLite WAL learning database managing FSRS flashcards, source-quote anchors,
/// and offline courses/quizzes.
pub struct LearnStore {
    conn: Mutex<Connection>,
}

impl fmt::Debug for LearnStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LearnStore").finish()
    }
}

impl LearnStore {
    pub fn open_in_memory() -> Result<Self, ArkError> {
        let conn = Connection::open_in_memory()
            .map_err(|e| ArkError::CatalogFailure(format!("learn sqlite open failed: {e}")))?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.init_schema()?;
        Ok(store)
    }

    pub fn open_file(db_path: impl AsRef<Path>) -> Result<Self, ArkError> {
        if let Some(parent) = db_path.as_ref().parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path.as_ref())
            .map_err(|e| ArkError::CatalogFailure(format!("learn sqlite open failed: {e}")))?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.init_schema()?;
        Ok(store)
    }

    /// Flushes any pending SQLite WAL frames into the main `.sqlite` file for safe live export.
    pub fn flush_wal(&self) -> Result<(), ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("learn sqlite mutex poisoned".into()))?;

        let existing_ver: u32 = guard
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap_or(0);
        if existing_ver > LEARN_SQLITE_SCHEMA_VERSION {
            return Err(ArkError::CatalogFailure(format!(
                "ARK Learn database uses schema v{existing_ver}, which requires a newer version of ARK (current engine supports up to v{LEARN_SQLITE_SCHEMA_VERSION})."
            )));
        }

        guard
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|e| ArkError::CatalogFailure(format!("learn wal checkpoint failed: {e}")))
    }

    fn init_schema(&self) -> Result<(), ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("learn sqlite mutex poisoned".into()))?;

        let existing_ver: u32 = guard
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap_or(0);
        if existing_ver > LEARN_SQLITE_SCHEMA_VERSION {
            return Err(ArkError::CatalogFailure(format!(
                "ARK Learn database uses schema v{existing_ver}, which requires a newer version of ARK (current engine supports up to v{LEARN_SQLITE_SCHEMA_VERSION})."
            )));
        }

        guard
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = NORMAL;
                 PRAGMA foreign_keys = ON;

                 CREATE TABLE IF NOT EXISTS flashcards (
                     card_id INTEGER PRIMARY KEY AUTOINCREMENT,
                     deck_name TEXT NOT NULL,
                     front_prompt TEXT NOT NULL,
                     back_answer TEXT NOT NULL,
                     source_package_id TEXT,
                     source_entry_path TEXT,
                     source_quote TEXT,
                     stability_days REAL NOT NULL,
                     difficulty REAL NOT NULL,
                     reps INTEGER NOT NULL,
                     lapses INTEGER NOT NULL,
                     last_review_unix INTEGER,
                     due_unix INTEGER NOT NULL
                 );

                 CREATE INDEX IF NOT EXISTS idx_flashcards_due ON flashcards(due_unix);
                 CREATE INDEX IF NOT EXISTS idx_flashcards_deck ON flashcards(deck_name);

                 CREATE TABLE IF NOT EXISTS courses (
                     course_id TEXT PRIMARY KEY,
                     title TEXT NOT NULL,
                     category TEXT NOT NULL,
                     total_lessons INTEGER NOT NULL,
                     manifest_json TEXT NOT NULL
                 );

                 CREATE TABLE IF NOT EXISTS lesson_progress (
                     course_id TEXT NOT NULL REFERENCES courses(course_id) ON DELETE CASCADE,
                     lesson_id TEXT NOT NULL,
                     best_score_pct INTEGER NOT NULL,
                     completed INTEGER NOT NULL,
                     updated_unix INTEGER NOT NULL,
                     PRIMARY KEY (course_id, lesson_id)
                 );",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("learn schema init failed: {e}")))?;

        if existing_ver < LEARN_SQLITE_SCHEMA_VERSION {
            guard
                .execute_batch(&format!(
                    "PRAGMA user_version = {LEARN_SQLITE_SCHEMA_VERSION};"
                ))
                .map_err(|e| {
                    ArkError::CatalogFailure(format!("learn user_version stamp failed: {e}"))
                })?;
        }
        Ok(())
    }

    /// Creates a flashcard (optionally anchored to a highlighted passage inside any ARK package).
    pub fn create_flashcard(
        &self,
        deck_name: &str,
        front_prompt: &str,
        back_answer: &str,
        source_package_id: Option<&PackageId>,
        source_entry_path: Option<&str>,
        source_quote: Option<&str>,
    ) -> Result<FlashcardRecord, ArkError> {
        let deck = if deck_name.trim().is_empty() {
            "General"
        } else {
            deck_name.trim()
        };
        if front_prompt.trim().is_empty() || back_answer.trim().is_empty() {
            return Err(ArkError::InvalidManifest(
                "flashcard front_prompt and back_answer must not be empty".into(),
            ));
        }

        let ts = now_unix();
        let mem = CardMemoryState::new_unseen(ts);
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("learn sqlite mutex poisoned".into()))?;

        guard
            .execute(
                "INSERT INTO flashcards (
                    deck_name, front_prompt, back_answer, source_package_id, source_entry_path,
                    source_quote, stability_days, difficulty, reps, lapses, last_review_unix, due_unix
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL, ?11)",
                params![
                    deck,
                    front_prompt.trim(),
                    back_answer.trim(),
                    source_package_id.map(PackageId::as_str),
                    source_entry_path,
                    source_quote,
                    mem.stability_days,
                    mem.difficulty,
                    mem.reps,
                    mem.lapses,
                    i64::try_from(mem.due_unix).unwrap_or(0),
                ],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("create_flashcard failed: {e}")))?;

        let card_id = guard.last_insert_rowid();
        Ok(FlashcardRecord {
            card_id,
            deck_name: deck.to_owned(),
            front_prompt: front_prompt.trim().to_owned(),
            back_answer: back_answer.trim().to_owned(),
            source_package_id: source_package_id.cloned(),
            source_entry_path: source_entry_path.map(str::to_owned),
            source_quote: source_quote.map(str::to_owned),
            memory: mem,
        })
    }

    pub fn list_due_cards(
        &self,
        as_of_unix: Option<u64>,
        deck_filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<FlashcardRecord>, ArkError> {
        let cutoff = i64::try_from(as_of_unix.unwrap_or_else(now_unix)).unwrap_or(i64::MAX);
        let lim = i64::try_from(limit.clamp(1, 200)).unwrap_or(50);

        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("learn sqlite mutex poisoned".into()))?;

        let sql = if deck_filter.is_some() {
            "SELECT card_id, deck_name, front_prompt, back_answer, source_package_id,
                    source_entry_path, source_quote, stability_days, difficulty, reps, lapses,
                    last_review_unix, due_unix
             FROM flashcards
             WHERE due_unix <= ?1 AND deck_name = ?2
             ORDER BY due_unix ASC
             LIMIT ?3"
        } else {
            "SELECT card_id, deck_name, front_prompt, back_answer, source_package_id,
                    source_entry_path, source_quote, stability_days, difficulty, reps, lapses,
                    last_review_unix, due_unix
             FROM flashcards
             WHERE due_unix <= ?1
             ORDER BY due_unix ASC
             LIMIT ?2"
        };

        let mut stmt = guard
            .prepare(sql)
            .map_err(|e| ArkError::CatalogFailure(format!("prepare due_cards failed: {e}")))?;

        let rows: Vec<FlashcardRecord> = if let Some(deck) = deck_filter {
            stmt.query_map(params![cutoff, deck, lim], Self::map_card_row)
                .map_err(|e| ArkError::CatalogFailure(format!("query due_cards failed: {e}")))?
                .filter_map(Result::ok)
                .collect()
        } else {
            stmt.query_map(params![cutoff, lim], Self::map_card_row)
                .map_err(|e| ArkError::CatalogFailure(format!("query due_cards failed: {e}")))?
                .filter_map(Result::ok)
                .collect()
        };
        Ok(rows)
    }

    pub fn list_all_flashcards(&self, limit: usize) -> Result<Vec<FlashcardRecord>, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("learn sqlite mutex poisoned".into()))?;
        let mut stmt = guard
            .prepare(
                "SELECT card_id, deck_name, front_prompt, back_answer, source_package_id,
                        source_entry_path, source_quote, stability_days, difficulty, reps, lapses,
                        last_review_unix, due_unix
                 FROM flashcards
                 ORDER BY due_unix ASC, card_id DESC
                 LIMIT ?1",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("list cards prepare failed: {e}")))?;
        let rows = stmt
            .query_map(params![limit as i64], Self::map_card_row)
            .map_err(|e| ArkError::CatalogFailure(format!("list cards query failed: {e}")))?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    }

    pub fn delete_flashcard(&self, card_id: i64) -> Result<(), ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("learn sqlite mutex poisoned".into()))?;
        guard
            .execute(
                "DELETE FROM flashcards WHERE card_id = ?1",
                params![card_id],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("delete card failed: {e}")))?;
        Ok(())
    }

    pub fn update_flashcard(
        &self,
        card_id: i64,
        deck_name: &str,
        front_prompt: &str,
        back_answer: &str,
    ) -> Result<FlashcardRecord, ArkError> {
        let deck = if deck_name.trim().is_empty() {
            "General"
        } else {
            deck_name.trim()
        };
        if front_prompt.trim().is_empty() || back_answer.trim().is_empty() {
            return Err(ArkError::InvalidManifest(
                "flashcard front_prompt and back_answer must not be empty".into(),
            ));
        }

        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("learn sqlite mutex poisoned".into()))?;
        let changed = guard
            .execute(
                "UPDATE flashcards
                 SET deck_name = ?1, front_prompt = ?2, back_answer = ?3
                 WHERE card_id = ?4",
                params![deck, front_prompt.trim(), back_answer.trim(), card_id],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("update_flashcard failed: {e}")))?;
        if changed == 0 {
            return Err(ArkError::EntryNotFound {
                package: "ark-learn".into(),
                path: format!("card/{card_id}"),
            });
        }
        guard
            .query_row(
                "SELECT card_id, deck_name, front_prompt, back_answer, source_package_id,
                        source_entry_path, source_quote, stability_days, difficulty, reps, lapses,
                        last_review_unix, due_unix
                 FROM flashcards WHERE card_id = ?1",
                params![card_id],
                Self::map_card_row,
            )
            .map_err(|e| ArkError::CatalogFailure(format!("lookup updated card failed: {e}")))
    }

    pub fn review_flashcard(
        &self,
        card_id: i64,
        rating: ReviewRating,
        review_unix: Option<u64>,
    ) -> Result<FlashcardRecord, ArkError> {
        let ts = review_unix.unwrap_or_else(now_unix);
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("learn sqlite mutex poisoned".into()))?;

        let mut card: FlashcardRecord = guard
            .query_row(
                "SELECT card_id, deck_name, front_prompt, back_answer, source_package_id,
                        source_entry_path, source_quote, stability_days, difficulty, reps, lapses,
                        last_review_unix, due_unix
                 FROM flashcards WHERE card_id = ?1",
                params![card_id],
                Self::map_card_row,
            )
            .optional()
            .map_err(|e| ArkError::CatalogFailure(format!("lookup card failed: {e}")))?
            .ok_or_else(|| ArkError::EntryNotFound {
                package: "ark-learn".into(),
                path: format!("card/{card_id}"),
            })?;

        let next_mem = schedule_fsrs_review(&card.memory, rating, ts);
        guard
            .execute(
                "UPDATE flashcards
                 SET stability_days = ?1,
                     difficulty = ?2,
                     reps = ?3,
                     lapses = ?4,
                     last_review_unix = ?5,
                     due_unix = ?6
                 WHERE card_id = ?7",
                params![
                    next_mem.stability_days,
                    next_mem.difficulty,
                    next_mem.reps,
                    next_mem.lapses,
                    next_mem
                        .last_review_unix
                        .and_then(|u| i64::try_from(u).ok()),
                    i64::try_from(next_mem.due_unix).unwrap_or(i64::MAX),
                    card_id,
                ],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("update flashcard failed: {e}")))?;

        card.memory = next_mem;
        Ok(card)
    }

    pub fn stats(&self, as_of_unix: Option<u64>) -> Result<DeckStats, ArkError> {
        let cutoff = i64::try_from(as_of_unix.unwrap_or_else(now_unix)).unwrap_or(i64::MAX);
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("learn sqlite mutex poisoned".into()))?;

        let total: i64 = guard
            .query_row("SELECT COUNT(*) FROM flashcards", [], |r| r.get(0))
            .map_err(|e| ArkError::CatalogFailure(format!("stats total failed: {e}")))?;
        let due: i64 = guard
            .query_row(
                "SELECT COUNT(*) FROM flashcards WHERE due_unix <= ?1",
                params![cutoff],
                |r| r.get(0),
            )
            .map_err(|e| ArkError::CatalogFailure(format!("stats due failed: {e}")))?;
        let mastered: i64 = guard
            .query_row(
                "SELECT COUNT(*) FROM flashcards WHERE stability_days >= 21.0",
                [],
                |r| r.get(0),
            )
            .map_err(|e| ArkError::CatalogFailure(format!("stats mastered failed: {e}")))?;

        Ok(DeckStats {
            total_cards: u64::try_from(total).unwrap_or(0),
            due_cards: u64::try_from(due).unwrap_or(0),
            mastered_cards: u64::try_from(mastered).unwrap_or(0),
        })
    }

    // --- Offline Courses & Quizzes ---

    pub fn import_course_json(&self, raw_json: &str) -> Result<OfflineCourseManifest, ArkError> {
        let manifest: OfflineCourseManifest = serde_json::from_str(raw_json)
            .map_err(|e| ArkError::InvalidManifest(format!("invalid course JSON: {e}")))?;
        manifest.validate()?;

        let canonical = serde_json::to_string(&manifest)
            .map_err(|e| ArkError::InvalidManifest(format!("course encode failed: {e}")))?;

        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("learn sqlite mutex poisoned".into()))?;
        guard
            .execute(
                "INSERT INTO courses (course_id, title, category, total_lessons, manifest_json)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(course_id) DO UPDATE SET
                    title = excluded.title,
                    category = excluded.category,
                    total_lessons = excluded.total_lessons,
                    manifest_json = excluded.manifest_json",
                params![
                    manifest.course_id,
                    manifest.title,
                    manifest.category,
                    i64::try_from(manifest.lessons.len()).unwrap_or(0),
                    canonical,
                ],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("upsert course failed: {e}")))?;
        Ok(manifest)
    }

    pub fn submit_lesson_quiz(
        &self,
        course_id: &str,
        lesson_id: &str,
        selected_indices: &[usize],
    ) -> Result<QuizGradeReport, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("learn sqlite mutex poisoned".into()))?;
        let raw_json: String = guard
            .query_row(
                "SELECT manifest_json FROM courses WHERE course_id = ?1",
                params![course_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| ArkError::CatalogFailure(format!("course lookup failed: {e}")))?
            .ok_or_else(|| ArkError::EntryNotFound {
                package: "ark-learn".into(),
                path: course_id.to_owned(),
            })?;

        let course: OfflineCourseManifest = serde_json::from_str(&raw_json)
            .map_err(|e| ArkError::InvalidManifest(format!("corrupt stored course: {e}")))?;
        let lesson = course
            .lessons
            .iter()
            .find(|l| l.lesson_id == lesson_id)
            .ok_or_else(|| ArkError::EntryNotFound {
                package: course_id.to_owned(),
                path: lesson_id.to_owned(),
            })?;

        let total_questions = lesson.quiz.len();
        let mut correct_count = 0usize;
        let mut explanations = Vec::with_capacity(total_questions);

        for (i, q) in lesson.quiz.iter().enumerate() {
            if selected_indices.get(i).copied() == Some(q.correct_index) {
                correct_count += 1;
            }
            explanations.push(q.explanation.clone());
        }

        let score_pct = (correct_count * 100)
            .checked_div(total_questions)
            .map_or(100u8, |v| u8::try_from(v).unwrap_or(100));
        let passed = score_pct >= course.passing_score_pct;

        guard
            .execute(
                "INSERT INTO lesson_progress (course_id, lesson_id, best_score_pct, completed, updated_unix)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(course_id, lesson_id) DO UPDATE SET
                    best_score_pct = MAX(lesson_progress.best_score_pct, excluded.best_score_pct),
                    completed = MAX(lesson_progress.completed, excluded.completed),
                    updated_unix = excluded.updated_unix",
                params![
                    course_id,
                    lesson_id,
                    i64::from(score_pct),
                    i64::from(u8::from(passed)),
                    i64::try_from(now_unix()).unwrap_or(0),
                ],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("record quiz progress failed: {e}")))?;

        Ok(QuizGradeReport {
            course_id: course_id.to_owned(),
            lesson_id: lesson_id.to_owned(),
            correct_count,
            total_questions,
            score_pct,
            passed,
            explanations,
        })
    }

    pub fn list_course_progress(&self) -> Result<Vec<CourseProgressSummary>, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("learn sqlite mutex poisoned".into()))?;
        let mut stmt = guard
            .prepare(
                "SELECT c.course_id, c.title, c.category, c.total_lessons,
                        (SELECT COUNT(*) FROM lesson_progress p
                         WHERE p.course_id = c.course_id AND p.completed = 1)
                 FROM courses c
                 ORDER BY c.title ASC",
            )
            .map_err(|e| {
                ArkError::CatalogFailure(format!("prepare course progress failed: {e}"))
            })?;

        let rows = stmt
            .query_map([], |r| {
                let total = usize::try_from(r.get::<_, i64>(3)?).unwrap_or(0);
                let done = usize::try_from(r.get::<_, i64>(4)?).unwrap_or(0);
                let pct = (done * 100)
                    .checked_div(total)
                    .map_or(0u8, |v| u8::try_from(v.min(100)).unwrap_or(100));
                Ok(CourseProgressSummary {
                    course_id: r.get(0)?,
                    title: r.get(1)?,
                    category: r.get(2)?,
                    completed_lessons: done,
                    total_lessons: total,
                    completion_pct: pct,
                })
            })
            .map_err(|e| ArkError::CatalogFailure(format!("query course progress failed: {e}")))?;

        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn get_course_detail(&self, course_id: &str) -> Result<CourseDetailView, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("learn sqlite mutex poisoned".into()))?;
        let raw_json: String = guard
            .query_row(
                "SELECT manifest_json FROM courses WHERE course_id = ?1",
                params![course_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| ArkError::CatalogFailure(format!("course detail lookup failed: {e}")))?
            .ok_or_else(|| ArkError::EntryNotFound {
                package: "ark-learn".into(),
                path: course_id.to_owned(),
            })?;

        let manifest: OfflineCourseManifest = serde_json::from_str(&raw_json)
            .map_err(|e| ArkError::InvalidManifest(format!("corrupt stored course: {e}")))?;

        let mut stmt = guard
            .prepare(
                "SELECT lesson_id, best_score_pct, completed
                 FROM lesson_progress
                 WHERE course_id = ?1",
            )
            .map_err(|e| {
                ArkError::CatalogFailure(format!("prepare lesson_progress failed: {e}"))
            })?;

        let lesson_progress = stmt
            .query_map(params![course_id], |r| {
                let score_i64: i64 = r.get(1)?;
                let done_i64: i64 = r.get(2)?;
                Ok(LessonProgressEntry {
                    lesson_id: r.get(0)?,
                    best_score_pct: u8::try_from(score_i64.clamp(0, 100)).unwrap_or(0),
                    completed: done_i64 != 0,
                })
            })
            .map_err(|e| ArkError::CatalogFailure(format!("query lesson_progress failed: {e}")))?
            .filter_map(Result::ok)
            .collect();

        Ok(CourseDetailView {
            manifest,
            lesson_progress,
        })
    }

    pub fn delete_course(&self, course_id: &str) -> Result<(), ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("learn sqlite mutex poisoned".into()))?;
        guard
            .execute(
                "DELETE FROM lesson_progress WHERE course_id = ?1",
                params![course_id],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("delete course progress failed: {e}")))?;
        guard
            .execute(
                "DELETE FROM courses WHERE course_id = ?1",
                params![course_id],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("delete course failed: {e}")))?;
        Ok(())
    }

    fn map_card_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<FlashcardRecord> {
        let pkg_opt: Option<String> = r.get(4)?;
        let last_opt: Option<i64> = r.get(11)?;
        let due_i64: i64 = r.get(12)?;
        Ok(FlashcardRecord {
            card_id: r.get(0)?,
            deck_name: r.get(1)?,
            front_prompt: r.get(2)?,
            back_answer: r.get(3)?,
            source_package_id: pkg_opt.and_then(|s| PackageId::parse(s).ok()),
            source_entry_path: r.get(5)?,
            source_quote: r.get(6)?,
            memory: CardMemoryState {
                stability_days: r.get(7)?,
                difficulty: r.get(8)?,
                reps: r.get(9)?,
                lapses: r.get(10)?,
                last_review_unix: last_opt.and_then(|v| u64::try_from(v).ok()),
                due_unix: u64::try_from(due_i64).unwrap_or(0),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_source_linked_flashcards_schedules_fsrs_and_grades_offline_courses() {
        let store = LearnStore::open_in_memory().expect("open learn store");
        let wiki = PackageId::parse("kiwix.wikipedia.en").expect("id");

        let card = store
            .create_flashcard(
                "Physics",
                "What is standard Earth surface gravity g?",
                "9.80665 m/s^2",
                Some(&wiki),
                Some("A/Gravity"),
                Some("Standard gravity is defined as 9.80665 m/s^2."),
            )
            .expect("create card");

        let due = store
            .list_due_cards(Some(card.memory.due_unix), Some("Physics"), 10)
            .expect("due cards");
        assert_eq!(due.len(), 1);

        let reviewed = store
            .review_flashcard(card.card_id, ReviewRating::Easy, Some(card.memory.due_unix))
            .expect("review easy");
        assert!(reviewed.memory.due_unix > card.memory.due_unix + 86_400);

        let course_json = r#"{
            "course_id": "ark.course.first-aid",
            "title": "Field First Aid Essentials",
            "category": "medicine",
            "passing_score_pct": 80,
            "lessons": [{
                "lesson_id": "hydration",
                "title": "Oral Rehydration Salts",
                "summary_markdown": "6 level teaspoons sugar + 0.5 level teaspoon salt per 1 liter clean water.",
                "linked_package_id": "ark:pkg:kiwix.mdwiki.en",
                "linked_entry_path": "Oral_rehydration_therapy",
                "quiz": [{
                    "prompt": "How much salt per 1 liter of clean water in standard ORS?",
                    "options": ["0.5 level teaspoon", "3 tablespoons", "None"],
                    "correct_index": 0,
                    "explanation": "Excess salt worsens hypernatremia; 0.5 level teaspoon (2.6g NaCl) is standard."
                }]
            }]
        }"#;
        store
            .import_course_json(course_json)
            .expect("import course");
        let report = store
            .submit_lesson_quiz("ark.course.first-aid", "hydration", &[0])
            .expect("submit quiz");
        assert!(report.passed);
        assert_eq!(report.score_pct, 100);

        let progress = store.list_course_progress().expect("list progress");
        assert_eq!(progress[0].completion_pct, 100);

        let detail = store
            .get_course_detail("ark.course.first-aid")
            .expect("get course detail");
        assert_eq!(detail.manifest.lessons.len(), 1);
        assert_eq!(detail.lesson_progress.len(), 1);
        assert!(detail.lesson_progress[0].completed);

        let edited = store
            .update_flashcard(
                card.card_id,
                "Physics Core",
                "Standard Earth gravity g0?",
                "9.80665 m/s^2",
            )
            .expect("update card");
        assert_eq!(edited.deck_name, "Physics Core");
        assert_eq!(edited.front_prompt, "Standard Earth gravity g0?");

        store
            .delete_course("ark.course.first-aid")
            .expect("delete course");
        assert!(
            store
                .list_course_progress()
                .expect("after delete")
                .is_empty()
        );
    }
}
