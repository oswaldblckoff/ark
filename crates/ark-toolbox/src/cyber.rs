use ark_types::ArkError;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256, Sha512};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum CyberOperation {
    Base64Encode,
    Base64Decode,
    HexEncode,
    HexDecode,
    UrlEncode,
    UrlDecode,
    Sha256,
    Sha512,
    JsonPrettify,
    JsonMinify,
    RegexTest { pattern: String },
    RadixConvert { from_base: u32, to_base: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CyberOutput {
    pub result_text: String,
    pub details: Option<String>,
}

/// Executes CyberChef-inspired data, encoding, hashing, formatting, and regex operations offline.
pub fn execute_cyber_operation(op: &CyberOperation, input: &str) -> Result<CyberOutput, ArkError> {
    match op {
        CyberOperation::Base64Encode => Ok(CyberOutput {
            result_text: BASE64_STD.encode(input.as_bytes()),
            details: None,
        }),
        CyberOperation::Base64Decode => {
            let bytes = BASE64_STD
                .decode(input.trim())
                .map_err(|e| ArkError::InvalidManifest(format!("invalid Base64 input: {e}")))?;
            Ok(CyberOutput {
                result_text: String::from_utf8_lossy(&bytes).into_owned(),
                details: Some(format!("decoded {} bytes", bytes.len())),
            })
        }
        CyberOperation::HexEncode => Ok(CyberOutput {
            result_text: hex::encode(input.as_bytes()),
            details: None,
        }),
        CyberOperation::HexDecode => {
            let clean: String = input.chars().filter(|c| !c.is_whitespace()).collect();
            let bytes = hex::decode(clean)
                .map_err(|e| ArkError::InvalidManifest(format!("invalid hex string: {e}")))?;
            Ok(CyberOutput {
                result_text: String::from_utf8_lossy(&bytes).into_owned(),
                details: Some(format!("decoded {} bytes", bytes.len())),
            })
        }
        CyberOperation::UrlEncode => Ok(CyberOutput {
            result_text: utf8_percent_encode(input, NON_ALPHANUMERIC).to_string(),
            details: None,
        }),
        CyberOperation::UrlDecode => Ok(CyberOutput {
            result_text: percent_decode_str(input).decode_utf8_lossy().into_owned(),
            details: None,
        }),
        CyberOperation::Sha256 => {
            let mut h = Sha256::new();
            h.update(input.as_bytes());
            Ok(CyberOutput {
                result_text: hex::encode(h.finalize()),
                details: Some(format!("SHA-256 of {} bytes", input.len())),
            })
        }
        CyberOperation::Sha512 => {
            let mut h = Sha512::new();
            h.update(input.as_bytes());
            Ok(CyberOutput {
                result_text: hex::encode(h.finalize()),
                details: Some(format!("SHA-512 of {} bytes", input.len())),
            })
        }
        CyberOperation::JsonPrettify => {
            let v: serde_json::Value = serde_json::from_str(input)
                .map_err(|e| ArkError::InvalidManifest(format!("JSON syntax error: {e}")))?;
            let pretty = serde_json::to_string_pretty(&v)
                .map_err(|e| ArkError::InvalidManifest(e.to_string()))?;
            Ok(CyberOutput {
                result_text: pretty,
                details: Some("valid JSON".into()),
            })
        }
        CyberOperation::JsonMinify => {
            let v: serde_json::Value = serde_json::from_str(input)
                .map_err(|e| ArkError::InvalidManifest(format!("JSON syntax error: {e}")))?;
            let compact =
                serde_json::to_string(&v).map_err(|e| ArkError::InvalidManifest(e.to_string()))?;
            Ok(CyberOutput {
                result_text: compact,
                details: Some("minified valid JSON".into()),
            })
        }
        CyberOperation::RegexTest { pattern } => {
            let re = Regex::new(pattern)
                .map_err(|e| ArkError::InvalidManifest(format!("invalid regex pattern: {e}")))?;
            let matches: Vec<String> = re
                .find_iter(input)
                .take(100)
                .enumerate()
                .map(|(i, m)| format!("#{} [{}..{}]: {}", i + 1, m.start(), m.end(), m.as_str()))
                .collect();
            let count = matches.len();
            Ok(CyberOutput {
                result_text: matches.join("\n"),
                details: Some(format!("{count} matches found")),
            })
        }
        CyberOperation::RadixConvert { from_base, to_base } => {
            if !(2..=36).contains(from_base) || !(2..=36).contains(to_base) {
                return Err(ArkError::InvalidManifest(
                    "radix bases must be within 2..=36".into(),
                ));
            }
            let clean = input.trim().replace('_', "");
            let val = u128::from_str_radix(&clean, *from_base).map_err(|e| {
                ArkError::InvalidManifest(format!("invalid base-{from_base} integer: {e}"))
            })?;
            Ok(CyberOutput {
                result_text: format_radix_u128(val, *to_base),
                details: Some(format!("decimal = {val}")),
            })
        }
    }
}

fn format_radix_u128(mut val: u128, base: u32) -> String {
    if val == 0 {
        return "0".to_owned();
    }
    const DIGITS: &[u8; 36] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut chars = Vec::new();
    let b = u128::from(base);
    while val > 0 {
        let rem = (val % b) as usize;
        chars.push(char::from(DIGITS[rem]));
        val /= b;
    }
    chars.into_iter().rev().collect()
}
