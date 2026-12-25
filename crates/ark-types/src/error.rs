use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    InvalidIdentifier,
    InvalidVirtualPath,
    OutOfBoundsRead,
    ReadLimitExceeded,
    IoFailure,
    CorruptHeader,
    UnsupportedVersion,
    BudgetExceeded,
    PackageAlreadyRegistered,
    PackageNotFound,
    GraphInvariantViolation,
}

#[derive(Debug, Error)]
pub enum ArkError {
    #[error("invalid {kind} identifier '{value}': {reason}")]
    InvalidIdentifier {
        kind: &'static str,
        value: String,
        reason: &'static str,
    },

    #[error("invalid virtual archive path '{path}': {reason}")]
    InvalidVirtualPath { path: String, reason: &'static str },

    #[error("out-of-bounds read at offset {offset} (len {len}) for source size {size}")]
    OutOfBoundsRead { offset: u64, len: usize, size: u64 },

    #[error("requested read of {requested} bytes exceeds safety limit of {limit} bytes")]
    ReadLimitExceeded { requested: usize, limit: usize },

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("resource budget exceeded for {dimension}: required {required}, limit {limit}")]
    BudgetExceeded {
        dimension: &'static str,
        required: u64,
        limit: u64,
    },

    #[error("package '{0}' is already registered")]
    PackageAlreadyRegistered(String),

    #[error("package '{0}' was not found")]
    PackageNotFound(String),

    #[error("graph invariant violation: {0}")]
    GraphInvariant(&'static str),
}

impl ArkError {
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::InvalidIdentifier { .. } => ErrorCode::InvalidIdentifier,
            Self::InvalidVirtualPath { .. } => ErrorCode::InvalidVirtualPath,
            Self::OutOfBoundsRead { .. } => ErrorCode::OutOfBoundsRead,
            Self::ReadLimitExceeded { .. } => ErrorCode::ReadLimitExceeded,
            Self::Io(_) => ErrorCode::IoFailure,
            Self::BudgetExceeded { .. } => ErrorCode::BudgetExceeded,
            Self::PackageAlreadyRegistered(_) => ErrorCode::PackageAlreadyRegistered,
            Self::PackageNotFound(_) => ErrorCode::PackageNotFound,
            Self::GraphInvariant(_) => ErrorCode::GraphInvariantViolation,
        }
    }
}
