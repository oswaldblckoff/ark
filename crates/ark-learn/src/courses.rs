use ark_types::ArkError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuizQuestion {
    pub prompt: String,
    pub options: Vec<String>,
    pub correct_index: usize,
    pub explanation: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourseLesson {
    pub lesson_id: String,
    pub title: String,
    pub summary_markdown: String,
    pub linked_package_id: Option<String>,
    pub linked_entry_path: Option<String>,
    pub quiz: Vec<QuizQuestion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineCourseManifest {
    pub course_id: String,
    pub title: String,
    pub category: String,
    pub passing_score_pct: u8,
    pub lessons: Vec<CourseLesson>,
}

impl OfflineCourseManifest {
    pub fn validate(&self) -> Result<(), ArkError> {
        if self.course_id.trim().is_empty() || self.title.trim().is_empty() {
            return Err(ArkError::InvalidManifest(
                "course_id and title must not be empty".into(),
            ));
        }
        if self.lessons.is_empty() {
            return Err(ArkError::InvalidManifest(
                "course must contain at least one lesson".into(),
            ));
        }
        for lesson in &self.lessons {
            for q in &lesson.quiz {
                if q.options.len() < 2 || q.correct_index >= q.options.len() {
                    return Err(ArkError::InvalidManifest(format!(
                        "invalid quiz options in lesson '{}'",
                        lesson.lesson_id
                    )));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuizGradeReport {
    pub course_id: String,
    pub lesson_id: String,
    pub correct_count: usize,
    pub total_questions: usize,
    pub score_pct: u8,
    pub passed: bool,
    pub explanations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourseProgressSummary {
    pub course_id: String,
    pub title: String,
    pub category: String,
    pub completed_lessons: usize,
    pub total_lessons: usize,
    pub completion_pct: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonProgressEntry {
    pub lesson_id: String,
    pub best_score_pct: u8,
    pub completed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourseDetailView {
    pub manifest: OfflineCourseManifest,
    pub lesson_progress: Vec<LessonProgressEntry>,
}
