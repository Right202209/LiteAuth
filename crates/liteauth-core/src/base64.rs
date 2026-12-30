use data_encoding::{BASE64, BASE64URL, BASE64URL_NOPAD, BASE64_NOPAD};

/// Defensive limit (Unicode scalar values) for raw decoder input.
pub const MAX_BASE64_INPUT_CHARS: usize = 1_048_576;
/// Maximum raw byte count for encoding, before Base64 expansion.
pub const MAX_BASE64_ENCODE_BYTES: usize = 1_048_576;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Base64Alphabet {
    #[default]
    Standard,
    UrlSafe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("输入内容超过 1 MiB（UTF-8 字节）上限，请分段编码")]
pub struct Base64EncodeError;

/// Encodes the input bytes as-is, with no whitespace normalization.
pub fn encode_base64(
    bytes: &[u8],
    alphabet: Base64Alphabet,
    padded: bool,
) -> Result<String, Base64EncodeError> {
    if bytes.len() > MAX_BASE64_ENCODE_BYTES {
        return Err(Base64EncodeError);
    }
    let encoding = match (alphabet, padded) {
        (Base64Alphabet::Standard, true) => BASE64,
        (Base64Alphabet::Standard, false) => BASE64_NOPAD,
        (Base64Alphabet::UrlSafe, true) => BASE64URL,
        (Base64Alphabet::UrlSafe, false) => BASE64URL_NOPAD,
    };
    Ok(encoding.encode(bytes))
}

/// Threshold above which excessive newlines in pasted text are collapsed to prevent layout stalls.
pub const MAX_RAW_NEWLINES_BEFORE_COLLAPSE: usize = 2_000;

/// Max decoded text length for synchronous JSON formatting preview.
pub const MAX_JSON_FORMAT_CHARS: usize = 262_144;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Base64DecodeOk {
    pub bytes: Vec<u8>,
    pub text: String,
    pub byte_length: usize,
    pub is_url_safe: bool,
    pub is_data_uri: bool,
    pub padding_added: bool,
    pub has_invalid_utf8: bool,
    pub has_binary_bytes: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Base64DecodeError {
    pub message: String,
    /// 0-based character index in the raw input string where the offending character appears.
    pub error_index: Option<usize>,
    /// The offending character when a specific invalid character caused the error.
    pub error_char: Option<char>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Base64DecodeResult {
    Empty,
    Ok(Base64DecodeOk),
    Error(Base64DecodeError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanitizeInputOutcome {
    pub value: String,
    pub rejected_oversized: bool,
    pub collapsed_whitespace: bool,
    pub original_length: usize,
}

/// Guards text input against oversized pastes (> 1 MiB raw) and pathological newline floods.
pub fn sanitize_base64_input(raw: &str) -> SanitizeInputOutcome {
    let char_count = raw.chars().count();
    if char_count > MAX_BASE64_INPUT_CHARS {
        return SanitizeInputOutcome {
            value: String::new(),
            rejected_oversized: true,
            collapsed_whitespace: false,
            original_length: char_count,
        };
    }

    let mut newline_count = 0usize;
    for b in raw.bytes() {
        if b == b'\n' || b == b'\r' {
            newline_count += 1;
            if newline_count > MAX_RAW_NEWLINES_BEFORE_COLLAPSE {
                break;
            }
        }
    }

    if newline_count > MAX_RAW_NEWLINES_BEFORE_COLLAPSE {
        let trimmed_start = raw.trim_start();
        if let Some(prefix_len) = find_data_uri_base64_prefix_len(trimmed_start) {
            let prefix = &trimmed_start[..prefix_len];
            let rest: String = trimmed_start[prefix_len..]
                .chars()
                .filter(|c| !is_base64_whitespace(*c))
                .collect();
            return SanitizeInputOutcome {
                value: format!("{prefix}{rest}"),
                rejected_oversized: false,
                collapsed_whitespace: true,
                original_length: char_count,
            };
        }
        let collapsed: String = raw.chars().filter(|c| !is_base64_whitespace(*c)).collect();
        return SanitizeInputOutcome {
            value: collapsed,
            rejected_oversized: false,
            collapsed_whitespace: true,
            original_length: char_count,
        };
    }

    SanitizeInputOutcome {
        value: raw.to_string(),
        rejected_oversized: false,
        collapsed_whitespace: false,
        original_length: char_count,
    }
}

/// Formats bytes into uppercase space-separated two-digit hex pairs.
pub fn format_bytes_as_hex(bytes: &[u8], max_bytes: Option<usize>) -> String {
    let len = max_bytes.map_or(bytes.len(), |limit| bytes.len().min(limit));
    if len == 0 {
        return String::new();
    }
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(len * 3 - 1);
    for (i, &b) in bytes[..len].iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Pretty-prints valid JSON objects or arrays; returns `None` for primitives, oversized text, or invalid JSON.
pub fn try_format_json(text: &str) -> Option<String> {
    if text.len() > MAX_JSON_FORMAT_CHARS {
        return None;
    }
    let trimmed = text.trim();
    if !trimmed.starts_with('{') && !trimmed.starts_with('[') {
        return None;
    }
    let parsed: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    if parsed.is_object() || parsed.is_array() {
        serde_json::to_string_pretty(&parsed).ok()
    } else {
        None
    }
}

/// Decodes standard Base64, Base64URL, unpadded Base64, and Data URI Base64 payloads.
pub fn decode_base64(raw: &str) -> Base64DecodeResult {
    let normalized = match validate_and_normalize_payload(raw) {
        NormalizedOutcome::Empty => return Base64DecodeResult::Empty,
        NormalizedOutcome::Error(err) => return Base64DecodeResult::Error(err),
        NormalizedOutcome::Ok(norm) => norm,
    };

    let bytes = match BASE64.decode(normalized.padded.as_bytes()) {
        Ok(bytes) => bytes,
        Err(_) => {
            return Base64DecodeResult::Error(Base64DecodeError {
                message: "无法解码该 Base64 字符串，请确认格式是否正确".to_string(),
                error_index: None,
                error_char: None,
            });
        }
    };

    let (text, has_invalid_utf8) = match String::from_utf8(bytes.clone()) {
        Ok(valid) => (valid, false),
        Err(_) => (String::from_utf8_lossy(&bytes).into_owned(), true),
    };
    let has_binary_bytes = has_invalid_utf8 || contains_control_bytes(&bytes);
    let byte_length = bytes.len();

    Base64DecodeResult::Ok(Base64DecodeOk {
        bytes,
        text,
        byte_length,
        is_url_safe: normalized.is_url_safe,
        is_data_uri: normalized.is_data_uri,
        padding_added: normalized.padding_added,
        has_invalid_utf8,
        has_binary_bytes,
    })
}

fn contains_control_bytes(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .any(|&b| b < 0x20 && b != b'\t' && b != b'\n' && b != b'\r')
}

fn format_offending_char(ch: char) -> String {
    let code = ch as u32;
    if code < 0x20 || code == 0x7f {
        format!("U+{code:04X}")
    } else {
        ch.to_string()
    }
}

fn is_base64_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{00a0}' || ch == '\u{feff}'
}

/// Matches `^data:[^,\r\n]*;\s*base64,` (case-insensitive) at the beginning of `s`,
/// returning the byte length of the prefix if matched.
fn find_data_uri_base64_prefix_len(s: &str) -> Option<usize> {
    if s.len() < 13 {
        return None;
    }
    let first_five = s.get(..5)?;
    if !first_five.eq_ignore_ascii_case("data:") {
        return None;
    }
    let mut end = s.len().min(256);
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    let header_slice = &s[..end];
    let comma_idx = header_slice.find(',')?;
    let before_comma = &header_slice[5..comma_idx];
    if before_comma.contains('\n') || before_comma.contains('\r') {
        return None;
    }
    let trimmed_before_comma = before_comma.trim_end();
    if trimmed_before_comma.len() < 6 {
        return None;
    }
    let tail_start = trimmed_before_comma.len() - 6;
    if !trimmed_before_comma
        .get(tail_start..)?
        .eq_ignore_ascii_case("base64")
    {
        return None;
    }
    let before_base64 = trimmed_before_comma[..tail_start].trim_end();
    if before_base64.ends_with(';') {
        Some(comma_idx + 1)
    } else {
        None
    }
}

struct NormalizedPayload {
    padded: String,
    is_url_safe: bool,
    is_data_uri: bool,
    padding_added: bool,
}

enum NormalizedOutcome {
    Empty,
    Error(Base64DecodeError),
    Ok(NormalizedPayload),
}

fn validate_and_normalize_payload(raw: &str) -> NormalizedOutcome {
    // O(1) fast guard for oversized inputs (bytes >= chars, so only count chars when bytes > limit)
    if raw.len() > MAX_BASE64_INPUT_CHARS && raw.chars().count() > MAX_BASE64_INPUT_CHARS {
        return NormalizedOutcome::Error(Base64DecodeError {
            message: "输入内容超过 1 MB 上限，请分段解码".to_string(),
            error_index: None,
            error_char: None,
        });
    }

    let mut start_byte = 0usize;
    let mut start_char_idx = 0usize;
    for (byte_idx, ch) in raw.char_indices() {
        if !is_base64_whitespace(ch) {
            start_byte = byte_idx;
            break;
        }
        start_char_idx += 1;
        start_byte = raw.len();
    }
    if start_byte >= raw.len() {
        return NormalizedOutcome::Empty;
    }

    let mut is_data_uri = false;
    let mut scan_byte = start_byte;
    let mut scan_char_idx = start_char_idx;
    if let Some(prefix_bytes) = find_data_uri_base64_prefix_len(&raw[start_byte..]) {
        is_data_uri = true;
        scan_char_idx += raw[start_byte..start_byte + prefix_bytes].chars().count();
        scan_byte = start_byte + prefix_bytes;
    }

    let mut compact = String::new();
    let mut has_standard_chars = false;
    let mut has_url_safe_chars = false;
    let mut first_pad_compact_idx: Option<usize> = None;
    let mut first_pad_raw_idx: Option<usize> = None;
    let mut pad_count = 0usize;

    for (offset, ch) in raw[scan_byte..].chars().enumerate() {
        let raw_char_idx = scan_char_idx + offset;
        if is_base64_whitespace(ch) {
            continue;
        }

        let is_alnum = ch.is_ascii_alphanumeric();
        let is_std = ch == '+' || ch == '/';
        let is_url = ch == '-' || ch == '_';
        let is_pad = ch == '=';

        if !is_alnum && !is_std && !is_url && !is_pad {
            return NormalizedOutcome::Error(Base64DecodeError {
                message: format!(
                    "第 {} 个字符 \"{}\" 无效（仅允许 A-Z、a-z、0-9、+/ 或 -_ 及末尾 =）",
                    raw_char_idx + 1,
                    format_offending_char(ch)
                ),
                error_index: Some(raw_char_idx),
                error_char: Some(ch),
            });
        }

        if is_std {
            if has_url_safe_chars {
                return NormalizedOutcome::Error(Base64DecodeError {
                    message: format!(
                        "第 {} 个字符 \"{}\" 与前面的 Base64URL (-_) 字符冲突，请检查输入",
                        raw_char_idx + 1,
                        ch
                    ),
                    error_index: Some(raw_char_idx),
                    error_char: Some(ch),
                });
            }
            has_standard_chars = true;
        } else if is_url {
            if has_standard_chars {
                return NormalizedOutcome::Error(Base64DecodeError {
                    message: format!(
                        "第 {} 个字符 \"{}\" 与前面的标准 Base64 (+/) 字符冲突，请检查输入",
                        raw_char_idx + 1,
                        ch
                    ),
                    error_index: Some(raw_char_idx),
                    error_char: Some(ch),
                });
            }
            has_url_safe_chars = true;
        }

        if is_pad {
            if first_pad_compact_idx.is_none() {
                first_pad_compact_idx = Some(compact.len());
                first_pad_raw_idx = Some(raw_char_idx);
            }
            pad_count += 1;
            if pad_count > 2 {
                return NormalizedOutcome::Error(Base64DecodeError {
                    message: format!(
                        "第 {} 个字符 \"=\" 无效：填充符 \"=\" 仅允许末尾出现 1~2 个",
                        raw_char_idx + 1
                    ),
                    error_index: Some(raw_char_idx),
                    error_char: Some('='),
                });
            }
        } else if let Some(pad_raw_idx) = first_pad_raw_idx {
            return NormalizedOutcome::Error(Base64DecodeError {
                message: format!(
                    "第 {} 个字符 \"=\" 位置无效（仅允许出现在末尾）",
                    pad_raw_idx + 1
                ),
                error_index: Some(pad_raw_idx),
                error_char: Some('='),
            });
        }

        compact.push(match ch {
            '-' => '+',
            '_' => '/',
            other => other,
        });
    }

    if compact.is_empty() {
        return if is_data_uri {
            NormalizedOutcome::Error(Base64DecodeError {
                message: "Data URI 中的 Base64 数据为空".to_string(),
                error_index: None,
                error_char: None,
            })
        } else {
            NormalizedOutcome::Empty
        };
    }

    if let Some(pad_raw_idx) = first_pad_raw_idx {
        if !compact.len().is_multiple_of(4) {
            return NormalizedOutcome::Error(Base64DecodeError {
                message: format!(
                    "第 {} 个字符 \"=\" 处填充长度无效：带填充符 \"=\" 的 Base64 长度必须为 4 的倍数",
                    pad_raw_idx + 1
                ),
                error_index: Some(pad_raw_idx),
                error_char: Some('='),
            });
        }
    } else if compact.len() % 4 == 1 {
        return NormalizedOutcome::Error(Base64DecodeError {
            message: "Base64 长度无效（有效字符数除以 4 余 1），请检查是否缺少字符".to_string(),
            error_index: None,
            error_char: None,
        });
    }

    let remainder = compact.len() % 4;
    let padding_added = remainder != 0;
    if padding_added {
        for _ in 0..(4 - remainder) {
            compact.push('=');
        }
    }

    NormalizedOutcome::Ok(NormalizedPayload {
        padded: compact,
        is_url_safe: has_url_safe_chars,
        is_data_uri,
        padding_added,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_empty_for_blank_or_whitespace_only_input() {
        assert_eq!(decode_base64(""), Base64DecodeResult::Empty);
        assert_eq!(decode_base64("   \n\t  "), Base64DecodeResult::Empty);
    }

    #[test]
    fn decodes_standard_ascii_and_multibyte_utf8() {
        let Base64DecodeResult::Ok(ascii) = decode_base64("SGVsbG8sIFdvcmxkIQ==") else {
            panic!("expected Ok");
        };
        assert_eq!(ascii.text, "Hello, World!");
        assert_eq!(ascii.byte_length, 13);
        assert_eq!(
            format_bytes_as_hex(&ascii.bytes, None),
            "48 65 6C 6C 6F 2C 20 57 6F 72 6C 64 21"
        );
        assert!(!ascii.is_url_safe);
        assert!(!ascii.is_data_uri);
        assert!(!ascii.padding_added);
        assert!(!ascii.has_invalid_utf8);
        assert!(!ascii.has_binary_bytes);

        // "你好，LiteAuth" in UTF-8 Base64
        let Base64DecodeResult::Ok(utf8) = decode_base64("5L2g5aW977yMTGl0ZUF1dGg=") else {
            panic!("expected Ok");
        };
        assert_eq!(utf8.text, "你好，LiteAuth");
        assert!(!utf8.has_invalid_utf8);
        assert!(!utf8.has_binary_bytes);
    }

    #[test]
    fn supports_url_safe_unpadded_whitespace_and_data_uri() {
        let Base64DecodeResult::Ok(url_safe) = decode_base64("--__") else {
            panic!("expected Ok");
        };
        assert!(url_safe.is_url_safe);
        assert_eq!(format_bytes_as_hex(&url_safe.bytes, None), "FB EF FF");
        assert!(url_safe.has_invalid_utf8);
        assert!(url_safe.has_binary_bytes);

        let Base64DecodeResult::Ok(unpadded) = decode_base64("SGVs\n bG8") else {
            panic!("expected Ok");
        };
        assert_eq!(unpadded.text, "Hello");
        assert!(unpadded.padding_added);

        let Base64DecodeResult::Ok(data_uri) =
            decode_base64("data:text/plain; charset=utf-8; base64,SGVsbG8=")
        else {
            panic!("expected Ok");
        };
        assert_eq!(data_uri.text, "Hello");
        assert!(data_uri.is_data_uri);
    }

    #[test]
    fn flags_nul_and_control_bytes_but_allows_whitespace_controls() {
        let Base64DecodeResult::Ok(nul) = decode_base64("AAAA") else {
            panic!("expected Ok");
        };
        assert!(!nul.has_invalid_utf8);
        assert!(nul.has_binary_bytes);
        assert_eq!(format_bytes_as_hex(&nul.bytes, None), "00 00 00");

        // "a\tb\nc\r" -> YQliCmMN
        let encoded = BASE64.encode(b"a\tb\nc\r");
        let Base64DecodeResult::Ok(ws) = decode_base64(&encoded) else {
            panic!("expected Ok");
        };
        assert!(!ws.has_binary_bytes);
    }

    #[test]
    fn rejects_oversized_inputs_and_collapses_newline_floods() {
        let oversized = "A".repeat(MAX_BASE64_INPUT_CHARS + 4);
        let Base64DecodeResult::Error(err) = decode_base64(&oversized) else {
            panic!("expected Error");
        };
        assert!(err.message.contains("1 MB"));

        let newline_flood = format!("QQ{}QQ", "\n".repeat(MAX_BASE64_INPUT_CHARS + 10));
        assert!(matches!(
            decode_base64(&newline_flood),
            Base64DecodeResult::Error(_)
        ));
        assert!(sanitize_base64_input(&newline_flood).rejected_oversized);

        let medium_newlines = format!("QQ{}QQ", "\n".repeat(5_000));
        let sanitized = sanitize_base64_input(&medium_newlines);
        assert!(!sanitized.rejected_oversized);
        assert!(sanitized.collapsed_whitespace);
        assert_eq!(sanitized.value, "QQQQ");
    }

    #[test]
    fn pinpoints_exact_offending_char_and_position() {
        let input = format!("{}!{}", "A".repeat(100), "A".repeat(99));
        let Base64DecodeResult::Error(err) = decode_base64(&input) else {
            panic!("expected Error");
        };
        assert!(err.message.contains("第 101 个字符"));
        assert!(err.message.contains('!'));
        assert_eq!(err.error_index, Some(100));
        assert_eq!(err.error_char, Some('!'));

        // Regression test: long multi-byte CJK input (>256 bytes) must not panic on UTF-8 boundary
        let long_cjk = "你".repeat(100);
        let Base64DecodeResult::Error(cjk_err) = decode_base64(&long_cjk) else {
            panic!("expected Error for CJK input");
        };
        assert_eq!(cjk_err.error_index, Some(0));
        assert_eq!(cjk_err.error_char, Some('你'));
    }

    #[test]
    fn rejects_malformed_base64_strings() {
        for bad in [
            "SGVs@bG8=",
            "abcde",
            "SG=VsbG8=",
            "SG===",
            "SGVs=",
            "ab+c-d==",
            "data:text/plain;base64,   ",
        ] {
            assert!(
                matches!(decode_base64(bad), Base64DecodeResult::Error(_)),
                "expected error for {bad:?}"
            );
        }
    }

    #[test]
    fn encodes_standard_and_url_safe_alphabets_with_optional_padding() {
        assert_eq!(
            encode_base64(&[0xfb, 0xff], Base64Alphabet::Standard, true).unwrap(),
            "+/8="
        );
        assert_eq!(
            encode_base64(&[0xfb, 0xff], Base64Alphabet::UrlSafe, true).unwrap(),
            "-_8="
        );
        assert_eq!(
            encode_base64(&[0xfb, 0xff], Base64Alphabet::Standard, false).unwrap(),
            "+/8"
        );
        assert_eq!(
            encode_base64(&[0xfb, 0xff], Base64Alphabet::UrlSafe, false).unwrap(),
            "-_8"
        );
    }

    #[test]
    fn encodes_empty_input_as_empty_string_for_both_alphabets() {
        assert_eq!(
            encode_base64(&[], Base64Alphabet::Standard, true).unwrap(),
            ""
        );
        assert_eq!(
            encode_base64(&[], Base64Alphabet::UrlSafe, false).unwrap(),
            ""
        );
    }

    #[test]
    fn preserves_utf8_and_whitespace_bytes_exactly() {
        let input = "  你好\t\n café  ";
        for alphabet in [Base64Alphabet::Standard, Base64Alphabet::UrlSafe] {
            let encoded = encode_base64(input.as_bytes(), alphabet, false).unwrap();
            let Base64DecodeResult::Ok(decoded) = decode_base64(&encoded) else {
                panic!("encoded UTF-8/whitespace input should decode");
            };
            assert_eq!(decoded.bytes, input.as_bytes());
            assert_eq!(decoded.text, input);
        }
    }

    #[test]
    fn accepts_maximum_encode_input_and_rejects_one_byte_over() {
        assert_eq!(MAX_BASE64_ENCODE_BYTES, 1_048_576);
        let maximum = vec![0x5a; MAX_BASE64_ENCODE_BYTES];
        let encoded = encode_base64(&maximum, Base64Alphabet::Standard, true).unwrap();
        assert_eq!(encoded.len(), 1_398_104);
        assert!(encoded.ends_with('='));

        let oversized = vec![0x5a; MAX_BASE64_ENCODE_BYTES + 1];
        assert!(encode_base64(&oversized, Base64Alphabet::Standard, true).is_err());
    }

    #[test]
    fn formats_hex_and_json_properly() {
        assert_eq!(format_bytes_as_hex(&[0x00, 0x0a, 0xff], None), "00 0A FF");
        assert_eq!(format_bytes_as_hex(&[0x00, 0x0a, 0xff], Some(2)), "00 0A");
        assert_eq!(format_bytes_as_hex(&[], None), "");

        assert_eq!(try_format_json("[1,2]").as_deref(), Some("[\n  1,\n  2\n]"));
        assert_eq!(
            try_format_json("{\"a\":1}").as_deref(),
            Some("{\n  \"a\": 1\n}")
        );
        assert!(try_format_json("123").is_none());
        assert!(try_format_json("\"hello\"").is_none());
        assert!(try_format_json("{broken").is_none());
    }
}
