use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ArkError;

fn validate_id(kind: &'static str, raw: &str) -> Result<(), ArkError> {
    if raw.is_empty() {
        return Err(ArkError::InvalidIdentifier {
            kind,
            value: raw.to_owned(),
            reason: "identifier must not be empty",
        });
    }
    if raw.len() > 128 {
        return Err(ArkError::InvalidIdentifier {
            kind,
            value: raw.to_owned(),
            reason: "identifier exceeds 128 characters",
        });
    }
    let valid_chars = raw
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
    if !valid_chars {
        return Err(ArkError::InvalidIdentifier {
            kind,
            value: raw.to_owned(),
            reason: "only ASCII alphanumeric characters and '.', '-', '_', ':' are permitted",
        });
    }
    Ok(())
}

macro_rules! define_ark_id {
    ($name:ident, $kind:literal, $prefix:literal) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn parse(value: impl Into<String>) -> Result<Self, ArkError> {
                let raw = value.into();
                validate_id($kind, &raw)?;
                let normalized = if raw.starts_with($prefix) {
                    raw
                } else {
                    format!("{}{}", $prefix, raw)
                };
                validate_id($kind, &normalized)?;
                Ok(Self(normalized))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

define_ark_id!(PackageId, "package", "ark:pkg:");
define_ark_id!(DocumentId, "document", "ark:doc:");
define_ark_id!(ConceptId, "concept", "ark:concept:");
define_ark_id!(ModuleId, "module", "ark:mod:");
define_ark_id!(ProfileId, "profile", "ark:profile:");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_preserves_prefix() {
        let a = PackageId::parse("kiwix.wikipedia.en").expect("valid package id");
        let b = PackageId::parse("ark:pkg:kiwix.wikipedia.en").expect("already prefixed");
        assert_eq!(a, b);
        assert_eq!(a.as_str(), "ark:pkg:kiwix.wikipedia.en");
    }

    #[test]
    fn rejects_unsafe_characters_and_empty_ids() {
        assert!(DocumentId::parse("").is_err());
        assert!(DocumentId::parse("../secret/file").is_err());
        assert!(ConceptId::parse("space not allowed").is_err());
    }
}
