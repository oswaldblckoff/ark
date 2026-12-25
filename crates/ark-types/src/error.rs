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
    CorruptArchive,
    UnsupportedVersion,
    UnsupportedFormat,
    EntryNotFound,
    RedirectLoop,
    DecompressionLimitExceeded,
    BudgetExceeded,
    PackageAlreadyRegistered,
    PackageNotFound,
    InvalidManifest,
    ChecksumMismatch,
    TransferFailure,
    IndexFailure,
    CatalogFailure,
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

    #[error("corrupt {format} archive: {reason}")]
    CorruptArchive {
        format: &'static str,
        reason: String,
    },

    #[error("unsupported {format} version or compression: {detail}")]
    UnsupportedFormat {
        format: &'static str,
        detail: String,
    },

    #[error("entry '{path}' was not found in package '{package}'")]
    EntryNotFound { package: String, path: String },

    #[error("redirect loop detected while resolving '{path}'")]
    RedirectLoop { path: String },

    #[error("decompressed stream exceeded safety budget of {limit} bytes")]
    DecompressionLimitExceeded { limit: usize },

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

    #[error("invalid package manifest: {0}")]
    InvalidManifest(String),

    #[error("SHA-256 checksum mismatch for '{package}': expected {expected}, actual {actual}")]
    ChecksumMismatch {
        package: String,
        expected: String,
        actual: String,
    },

    #[error("package transfer failed: {0}")]
    TransferFailure(String),

    #[error("search index error: {0}")]
    IndexFailure(String),

    #[error("metadata catalog error: {0}")]
    CatalogFailure(String),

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
            Self::CorruptArchive { .. } => ErrorCode::CorruptArchive,
            Self::UnsupportedFormat { .. } => ErrorCode::UnsupportedFormat,
            Self::EntryNotFound { .. } => ErrorCode::EntryNotFound,
            Self::RedirectLoop { .. } => ErrorCode::RedirectLoop,
            Self::DecompressionLimitExceeded { .. } => ErrorCode::DecompressionLimitExceeded,
            Self::BudgetExceeded { .. } => ErrorCode::BudgetExceeded,
            Self::PackageAlreadyRegistered(_) => ErrorCode::PackageAlreadyRegistered,
            Self::PackageNotFound(_) => ErrorCode::PackageNotFound,
            Self::InvalidManifest(_) => ErrorCode::InvalidManifest,
            Self::ChecksumMismatch { .. } => ErrorCode::ChecksumMismatch,
            Self::TransferFailure(_) => ErrorCode::TransferFailure,
            Self::IndexFailure(_) => ErrorCode::IndexFailure,
            Self::CatalogFailure(_) => ErrorCode::CatalogFailure,
            Self::GraphInvariant(_) => ErrorCode::GraphInvariantViolation,
        }
    }
}
