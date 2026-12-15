use data_encoding::BASE64;
use url::Url;
use zeroize::Zeroizing;

use crate::error::{LiteAuthError, Result};
use crate::otp::uri::ParsedOtpAccount;
use crate::otp::{encode_base32_secret, OtpAlgorithm, OtpType, DEFAULT_PERIOD};
use crate::vault::model::SkippedImportItem;

/// Maximum decoded migration payload size (256 KiB) to guard against malformed inputs.
const MAX_MIGRATION_BYTES: usize = 256 * 1024;
const MAX_MIGRATION_URI_LEN: usize = 512 * 1024;
const MAX_MIGRATION_B64_LEN: usize = 360 * 1024;
const MAX_MIGRATION_ACCOUNTS: usize = 500;

/// Detailed result of parsing a Google Authenticator migration payload.
pub struct MigrationParseReport {
    pub accounts: Vec<ParsedOtpAccount>,
    pub skipped_invalid: Vec<SkippedImportItem>,
}

/// Parses a Google Authenticator export URI (`otpauth-migration://offline?data=...`)
/// containing a Base64-encoded Protobuf `MigrationPayload`.
///
/// Protobuf wire schema (Google Authenticator):
/// ```proto
/// message MigrationPayload {
///   repeated OtpParameters otp_parameters = 1;
///   int32 version = 2;
///   int32 batch_size = 3;
///   int32 batch_index = 4;
///   int32 batch_id = 5;
/// }
/// message OtpParameters {
///   bytes secret = 1;
///   string name = 2;
///   string issuer = 3;
///   Algorithm algorithm = 4; // 1=SHA1, 2=SHA256, 3=SHA512
///   DigitCount digits = 5;   // 1=SIX, 2=EIGHT
///   OtpType type = 6;        // 1=HOTP, 2=TOTP
///   int64 counter = 7;
/// }
/// ```
pub fn parse_migration_uri(raw_uri: &str) -> Result<Vec<ParsedOtpAccount>> {
    let raw_bytes = decode_migration_uri_bytes(raw_uri)?;
    decode_migration_payload(&raw_bytes)
}

/// Parses a Google Authenticator migration URI while collecting per-entry failures instead of
/// aborting the entire batch on a single bad entry. Returns an error only if the outer payload is
/// malformed or zero valid accounts could be decoded.
pub fn parse_migration_uri_detailed(raw_uri: &str) -> Result<MigrationParseReport> {
    let raw_bytes = decode_migration_uri_bytes(raw_uri)?;
    decode_migration_payload_detailed(&raw_bytes)
}

fn decode_migration_uri_bytes(raw_uri: &str) -> Result<Zeroizing<Vec<u8>>> {
    let trimmed = raw_uri.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_MIGRATION_URI_LEN {
        return Err(LiteAuthError::InvalidMigrationData(
            "Migration URI is empty or exceeds size limit".into(),
        ));
    }

    let parsed = Url::parse(trimmed)
        .map_err(|_| LiteAuthError::InvalidMigrationData("Malformed migration URI".into()))?;

    if !parsed.scheme().eq_ignore_ascii_case("otpauth-migration") {
        return Err(LiteAuthError::InvalidMigrationData(
            "URI scheme must be otpauth-migration://".into(),
        ));
    }

    let data_param = Zeroizing::new(
        parsed
            .query_pairs()
            .find(|(k, _)| k == "data")
            .map(|(_, v)| v.into_owned())
            .ok_or_else(|| {
                LiteAuthError::InvalidMigrationData("Missing data query parameter".into())
            })?,
    );

    if data_param.is_empty() || data_param.len() > MAX_MIGRATION_B64_LEN {
        return Err(LiteAuthError::InvalidMigrationData(
            "Migration payload is empty or exceeds size limit".into(),
        ));
    }

    // Google Authenticator sometimes encodes '+' as space in query strings
    let normalized_b64 = Zeroizing::new(data_param.replace(' ', "+"));
    let raw_bytes = Zeroizing::new(
        BASE64
            .decode(normalized_b64.as_bytes())
            .map_err(|_| LiteAuthError::InvalidMigrationData("Invalid Base64 data".into()))?,
    );

    if raw_bytes.len() > MAX_MIGRATION_BYTES {
        return Err(LiteAuthError::InvalidMigrationData(
            "Migration payload exceeds size limit".into(),
        ));
    }

    Ok(raw_bytes)
}

fn format_entry_label(index: usize, issuer: &str, name: &str) -> String {
    match (issuer.is_empty(), name.is_empty()) {
        (false, false) => format!("第 {index} 条（{issuer} / {name}）"),
        (false, true) => format!("第 {index} 条（{issuer}）"),
        (true, false) => format!("第 {index} 条（{name}）"),
        (true, true) => format!("第 {index} 条"),
    }
}

fn decode_migration_payload(bytes: &[u8]) -> Result<Vec<ParsedOtpAccount>> {
    let report = decode_migration_payload_detailed(bytes)?;
    if let Some(first_bad) = report.skipped_invalid.first() {
        let label = format_entry_label(first_bad.index, &first_bad.issuer, &first_bad.name);
        return Err(LiteAuthError::InvalidMigrationData(format!(
            "{label}: {}",
            first_bad.reason
        )));
    }
    Ok(report.accounts)
}

fn decode_migration_payload_detailed(bytes: &[u8]) -> Result<MigrationParseReport> {
    let mut pos = 0;
    let mut accounts = Vec::new();
    let mut skipped_invalid = Vec::new();
    let mut entry_index: usize = 0;

    while pos < bytes.len() {
        let tag = read_varint(bytes, &mut pos)?;
        let field_number = tag >> 3;
        let wire_type = tag & 0x07;

        match (field_number, wire_type) {
            (1, 2) => {
                if entry_index >= MAX_MIGRATION_ACCOUNTS {
                    return Err(LiteAuthError::InvalidMigrationData(
                        "Too many accounts in migration payload".into(),
                    ));
                }
                entry_index += 1;
                let sub = read_length_delimited(bytes, &mut pos)?;
                match decode_otp_parameters(sub) {
                    Ok(acc) => accounts.push(acc),
                    Err((issuer, name, err)) => {
                        skipped_invalid.push(SkippedImportItem {
                            index: entry_index,
                            issuer,
                            name,
                            reason: err.to_string(),
                        });
                    }
                }
            }
            _ => skip_field(bytes, &mut pos, wire_type)?,
        }
    }

    if entry_index == 0 {
        return Err(LiteAuthError::InvalidMigrationData(
            "Migration payload contains no accounts".into(),
        ));
    }

    if accounts.is_empty() {
        if let Some(first_bad) = skipped_invalid.first() {
            let label = format_entry_label(first_bad.index, &first_bad.issuer, &first_bad.name);
            return Err(LiteAuthError::InvalidMigrationData(format!(
                "{label}: {}",
                first_bad.reason
            )));
        }
        return Err(LiteAuthError::InvalidMigrationData(
            "Migration payload contains no valid accounts".into(),
        ));
    }

    Ok(MigrationParseReport {
        accounts,
        skipped_invalid,
    })
}

fn decode_otp_parameters(
    bytes: &[u8],
) -> std::result::Result<ParsedOtpAccount, (String, String, LiteAuthError)> {
    let mut pos = 0;
    let mut secret_bytes: Option<Zeroizing<Vec<u8>>> = None;
    let mut name = String::new();
    let mut issuer = String::new();
    let mut algorithm = OtpAlgorithm::Sha1;
    let mut digits: u8 = 6;
    let mut otp_type = OtpType::Totp;
    let mut counter: u64 = 0;
    let mut first_err: Option<LiteAuthError> = None;

    while pos < bytes.len() {
        let tag = match read_varint(bytes, &mut pos) {
            Ok(t) => t,
            Err(e) => return Err((issuer, name, e)),
        };
        let field_number = tag >> 3;
        let wire_type = tag & 0x07;

        match (field_number, wire_type) {
            (1, 2) => {
                let raw = match read_length_delimited(bytes, &mut pos) {
                    Ok(r) => r,
                    Err(e) => return Err((issuer, name, e)),
                };
                secret_bytes = Some(Zeroizing::new(raw.to_vec()));
            }
            (2, 2) => {
                let raw = match read_length_delimited(bytes, &mut pos) {
                    Ok(r) => r,
                    Err(e) => return Err((issuer, name, e)),
                };
                match std::str::from_utf8(raw) {
                    Ok(s) => name = s.trim().to_string(),
                    Err(_) if first_err.is_none() => {
                        first_err = Some(LiteAuthError::InvalidMigrationData(
                            "Invalid UTF-8 in name".into(),
                        ));
                    }
                    Err(_) => {}
                }
            }
            (3, 2) => {
                let raw = match read_length_delimited(bytes, &mut pos) {
                    Ok(r) => r,
                    Err(e) => return Err((issuer, name, e)),
                };
                match std::str::from_utf8(raw) {
                    Ok(s) => issuer = s.trim().to_string(),
                    Err(_) if first_err.is_none() => {
                        first_err = Some(LiteAuthError::InvalidMigrationData(
                            "Invalid UTF-8 in issuer".into(),
                        ));
                    }
                    Err(_) => {}
                }
            }
            (4, 0) => match read_varint(bytes, &mut pos) {
                Ok(0 | 1) => algorithm = OtpAlgorithm::Sha1,
                Ok(2) => algorithm = OtpAlgorithm::Sha256,
                Ok(3) => algorithm = OtpAlgorithm::Sha512,
                Ok(_) if first_err.is_none() => {
                    first_err = Some(LiteAuthError::InvalidMigrationData(
                        "Unsupported algorithm in migration entry".into(),
                    ));
                }
                Ok(_) => {}
                Err(e) => return Err((issuer, name, e)),
            },
            (5, 0) => match read_varint(bytes, &mut pos) {
                Ok(0 | 1) => digits = 6,
                Ok(2) => digits = 8,
                Ok(_) if first_err.is_none() => {
                    first_err = Some(LiteAuthError::InvalidMigrationData(
                        "Unsupported digit count in migration entry".into(),
                    ));
                }
                Ok(_) => {}
                Err(e) => return Err((issuer, name, e)),
            },
            (6, 0) => match read_varint(bytes, &mut pos) {
                Ok(1) => otp_type = OtpType::Hotp,
                Ok(0 | 2) => otp_type = OtpType::Totp,
                Ok(_) if first_err.is_none() => {
                    first_err = Some(LiteAuthError::InvalidMigrationData(
                        "Unsupported OTP type in migration entry".into(),
                    ));
                }
                Ok(_) => {}
                Err(e) => return Err((issuer, name, e)),
            },
            (7, 0) => match read_varint(bytes, &mut pos) {
                Ok(v) => counter = v,
                Err(e) => return Err((issuer, name, e)),
            },
            _ => {
                if let Err(e) = skip_field(bytes, &mut pos, wire_type) {
                    return Err((issuer, name, e));
                }
            }
        }
    }

    // Normalize issuer/name before returning errors so diagnostics always carry clear labels
    if issuer.is_empty() {
        if let Some((prefix, rest)) = name.split_once(':') {
            issuer = prefix.trim().to_string();
            name = rest.trim().to_string();
        }
    }

    if let Some(err) = first_err {
        return Err((issuer, name, err));
    }

    let raw_secret = match secret_bytes {
        Some(s) => s,
        None => {
            return Err((
                issuer,
                name,
                LiteAuthError::InvalidMigrationData("Migration entry missing secret".into()),
            ))
        }
    };
    let secret = match encode_base32_secret(&raw_secret) {
        Ok(s) => s,
        Err(e) => return Err((issuer, name, e)),
    };

    if name.is_empty() {
        name = if issuer.is_empty() {
            "Imported Account".to_string()
        } else {
            issuer.clone()
        };
    }

    Ok(ParsedOtpAccount {
        issuer,
        name,
        secret,
        otp_type,
        algorithm,
        digits,
        period: DEFAULT_PERIOD,
        counter,
    })
}

fn read_varint(bytes: &[u8], pos: &mut usize) -> Result<u64> {
    let mut result: u64 = 0;
    let mut shift: u32 = 0;

    while *pos < bytes.len() {
        let b = bytes[*pos];
        *pos += 1;
        if shift >= 64 {
            return Err(LiteAuthError::InvalidMigrationData(
                "Varint overflow".into(),
            ));
        }
        result |= u64::from(b & 0x7f) << shift;
        if (b & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
    }

    Err(LiteAuthError::InvalidMigrationData(
        "Truncated varint".into(),
    ))
}

fn read_length_delimited<'a>(bytes: &'a [u8], pos: &mut usize) -> Result<&'a [u8]> {
    let len_u64 = read_varint(bytes, pos)?;
    let len = usize::try_from(len_u64)
        .map_err(|_| LiteAuthError::InvalidMigrationData("Length overflow".into()))?;
    let end = pos
        .checked_add(len)
        .ok_or_else(|| LiteAuthError::InvalidMigrationData("Length overflow".into()))?;
    if end > bytes.len() {
        return Err(LiteAuthError::InvalidMigrationData(
            "Truncated length-delimited field".into(),
        ));
    }
    let slice = &bytes[*pos..end];
    *pos = end;
    Ok(slice)
}

fn skip_field(bytes: &[u8], pos: &mut usize, wire_type: u64) -> Result<()> {
    match wire_type {
        0 => {
            let _ = read_varint(bytes, pos)?;
            Ok(())
        }
        1 => {
            if pos.checked_add(8).map_or(true, |end| end > bytes.len()) {
                return Err(LiteAuthError::InvalidMigrationData(
                    "Truncated 64-bit field".into(),
                ));
            }
            *pos += 8;
            Ok(())
        }
        2 => {
            let _ = read_length_delimited(bytes, pos)?;
            Ok(())
        }
        5 => {
            if pos.checked_add(4).map_or(true, |end| end > bytes.len()) {
                return Err(LiteAuthError::InvalidMigrationData(
                    "Truncated 32-bit field".into(),
                ));
            }
            *pos += 4;
            Ok(())
        }
        _ => Err(LiteAuthError::InvalidMigrationData(
            "Unsupported Protobuf wire type".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn encode_bytes_field(field_num: u64, data: &[u8], out: &mut Vec<u8>) {
        encode_varint((field_num << 3) | 2, out);
        encode_varint(data.len() as u64, out);
        out.extend_from_slice(data);
    }

    fn encode_varint_field(field_num: u64, val: u64, out: &mut Vec<u8>) {
        encode_varint(field_num << 3, out);
        encode_varint(val, out);
    }

    #[test]
    fn decode_google_authenticator_migration_uri() {
        // Entry 1: TOTP GitHub
        let mut entry1 = Vec::new();
        encode_bytes_field(1, b"Hello!\xDE\xAD\xBE\xEF", &mut entry1);
        encode_bytes_field(2, b"alice@example.com", &mut entry1);
        encode_bytes_field(3, b"GitHub", &mut entry1);
        encode_varint_field(4, 1, &mut entry1); // SHA1
        encode_varint_field(5, 1, &mut entry1); // 6 digits
        encode_varint_field(6, 2, &mut entry1); // TOTP

        // Entry 2: HOTP AWS 8-digit SHA256
        let mut entry2 = Vec::new();
        encode_bytes_field(1, b"1234567890", &mut entry2);
        encode_bytes_field(2, b"AWS:prod-admin", &mut entry2);
        encode_varint_field(4, 2, &mut entry2); // SHA256
        encode_varint_field(5, 2, &mut entry2); // 8 digits
        encode_varint_field(6, 1, &mut entry2); // HOTP
        encode_varint_field(7, 9, &mut entry2); // counter = 9

        let mut payload = Vec::new();
        encode_bytes_field(1, &entry1, &mut payload);
        encode_bytes_field(1, &entry2, &mut payload);
        encode_varint_field(2, 1, &mut payload); // version = 1

        let b64 = BASE64.encode(&payload);
        let uri = format!(
            "otpauth-migration://offline?data={}",
            url::form_urlencoded::byte_serialize(b64.as_bytes()).collect::<String>()
        );

        let accounts = parse_migration_uri(&uri).unwrap();
        assert_eq!(accounts.len(), 2);

        assert_eq!(accounts[0].issuer, "GitHub");
        assert_eq!(accounts[0].name, "alice@example.com");
        assert_eq!(accounts[0].secret.as_str(), "JBSWY3DPEHPK3PXP");
        assert_eq!(accounts[0].otp_type, OtpType::Totp);
        assert_eq!(accounts[0].algorithm, OtpAlgorithm::Sha1);
        assert_eq!(accounts[0].digits, 6);

        assert_eq!(accounts[1].issuer, "AWS");
        assert_eq!(accounts[1].name, "prod-admin");
        assert_eq!(accounts[1].otp_type, OtpType::Hotp);
        assert_eq!(accounts[1].algorithm, OtpAlgorithm::Sha256);
        assert_eq!(accounts[1].digits, 8);
        assert_eq!(accounts[1].counter, 9);
    }

    #[test]
    fn reject_invalid_migration_uris() {
        assert!(parse_migration_uri("otpauth://totp/test").is_err());
        assert!(parse_migration_uri("otpauth-migration://offline").is_err());
        assert!(parse_migration_uri("otpauth-migration://offline?data=!!!").is_err());
        assert!(parse_migration_uri("otpauth-migration://offline?data=").is_err());
    }

    #[test]
    fn migration_detailed_reports_bad_entry_index_and_preserves_valid_entries() {
        // Entry 1: valid
        let mut entry1 = Vec::new();
        encode_bytes_field(1, b"Hello!\xDE\xAD\xBE\xEF", &mut entry1);
        encode_bytes_field(2, b"alice@example.com", &mut entry1);
        encode_bytes_field(3, b"GitHub", &mut entry1);

        // Entry 2: missing secret (bad)
        let mut entry2 = Vec::new();
        encode_bytes_field(2, b"broken@example.com", &mut entry2);
        encode_bytes_field(3, b"BrokenSvc", &mut entry2);

        // Entry 3: valid
        let mut entry3 = Vec::new();
        encode_bytes_field(1, b"1234567890", &mut entry3);
        encode_bytes_field(2, b"bob@example.com", &mut entry3);
        encode_bytes_field(3, b"AWS", &mut entry3);

        let mut payload = Vec::new();
        encode_bytes_field(1, &entry1, &mut payload);
        encode_bytes_field(1, &entry2, &mut payload);
        encode_bytes_field(1, &entry3, &mut payload);

        let b64 = BASE64.encode(&payload);
        let uri = format!(
            "otpauth-migration://offline?data={}",
            url::form_urlencoded::byte_serialize(b64.as_bytes()).collect::<String>()
        );

        // Strict parse includes entry index and issuer/name in error
        let err = parse_migration_uri(&uri).unwrap_err().to_string();
        assert!(err.contains("第 2 条"));
        assert!(err.contains("BrokenSvc"));
        assert!(err.contains("broken@example.com"));

        // Detailed parse skips bad entry #2 and preserves entries #1 and #3
        let report = parse_migration_uri_detailed(&uri).unwrap();
        assert_eq!(report.accounts.len(), 2);
        assert_eq!(report.skipped_invalid.len(), 1);
        assert_eq!(report.skipped_invalid[0].index, 2);
        assert_eq!(report.skipped_invalid[0].issuer, "BrokenSvc");
        assert_eq!(report.skipped_invalid[0].name, "broken@example.com");
    }
}
