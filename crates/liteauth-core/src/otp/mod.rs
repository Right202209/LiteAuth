pub mod migration;
pub mod uri;

use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use zeroize::Zeroizing;

use crate::error::{LiteAuthError, Result};

pub const DEFAULT_DIGITS: u8 = 6;
pub const DEFAULT_PERIOD: u32 = 30;
pub const WARNING_THRESHOLD_MS: u64 = 5_000;
pub const MIN_PERIOD: u32 = 1;
pub const MAX_PERIOD: u32 = 3_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum OtpType {
    #[default]
    Totp,
    Hotp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "UPPERCASE")]
pub enum OtpAlgorithm {
    #[default]
    Sha1,
    Sha256,
    Sha512,
}

impl OtpAlgorithm {
    pub fn as_uri_str(self) -> &'static str {
        match self {
            Self::Sha1 => "SHA1",
            Self::Sha256 => "SHA256",
            Self::Sha512 => "SHA512",
        }
    }

    pub fn parse_str(value: &str) -> Result<Self> {
        match value.trim().to_ascii_uppercase().as_str() {
            "SHA1" | "SHA-1" => Ok(Self::Sha1),
            "SHA256" | "SHA-256" => Ok(Self::Sha256),
            "SHA512" | "SHA-512" => Ok(Self::Sha512),
            _ => Err(LiteAuthError::InvalidInput(
                "Unsupported OTP algorithm; expected SHA1, SHA256, or SHA512".into(),
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TotpSnapshot {
    pub code: String,
    pub remaining_ms: u64,
    pub period_ms: u64,
    pub is_expiring: bool,
}

/// Validates digits (6 or 8) and period bounds.
pub fn validate_otp_params(otp_type: OtpType, digits: u8, period: u32) -> Result<()> {
    if digits != 6 && digits != 8 {
        return Err(LiteAuthError::InvalidInput(
            "OTP digits must be 6 or 8".into(),
        ));
    }
    if otp_type == OtpType::Totp && !(MIN_PERIOD..=MAX_PERIOD).contains(&period) {
        return Err(LiteAuthError::InvalidInput(format!(
            "TOTP period must be between {MIN_PERIOD} and {MAX_PERIOD} seconds"
        )));
    }
    Ok(())
}

/// Minimum unpadded Base32 secret length accepted for new accounts (16 chars = 80 bits).
pub const MIN_BASE32_SECRET_CHARS: usize = 16;

/// Maximum raw Base32 secret length accepted from user or import input.
pub const MAX_BASE32_SECRET_LEN: usize = 512;

fn is_valid_base32_char(ch: char) -> bool {
    ch.is_ascii_uppercase() || ('2'..='7').contains(&ch)
}

fn clean_base32_input(raw: &str) -> Result<Zeroizing<String>> {
    if raw.len() > MAX_BASE32_SECRET_LEN {
        return Err(LiteAuthError::InvalidSecret);
    }
    let mut cleaned = Zeroizing::new(String::with_capacity(raw.len()));
    for ch in raw.chars() {
        if !ch.is_whitespace() && ch != '-' {
            cleaned.push(ch.to_ascii_uppercase());
        }
    }
    while cleaned.ends_with('=') {
        cleaned.pop();
    }
    if cleaned.is_empty() {
        return Err(LiteAuthError::InvalidSecret);
    }
    if !cleaned.chars().all(is_valid_base32_char) {
        return Err(LiteAuthError::InvalidSecretChars);
    }
    Ok(cleaned)
}

/// Canonicalizes a Base32 secret without enforcing minimum new-account length.
/// Used for exporting URIs and restoring legacy backups that may contain shorter keys.
pub fn canonicalize_base32_secret(raw: &str) -> Result<Zeroizing<String>> {
    let cleaned = clean_base32_input(raw)?;
    let decoded = decode_base32_secret(&cleaned)?;
    if decoded.is_empty() {
        return Err(LiteAuthError::InvalidSecret);
    }
    Ok(cleaned)
}

/// Normalizes a user-supplied Base32 secret for new accounts: strips whitespace and hyphens,
/// converts to uppercase, strips trailing '=' padding, distinguishes illegal characters
/// from short keys (< 16 Base32 chars / 80 bits), and validates strict Base32 decoding.
pub fn normalize_base32_secret(raw: &str) -> Result<Zeroizing<String>> {
    let cleaned = clean_base32_input(raw)?;
    if cleaned.len() < MIN_BASE32_SECRET_CHARS {
        return Err(LiteAuthError::SecretTooShort);
    }

    // Validate that it cleanly decodes as Base32 (RFC 4648) with non-empty key bytes.
    let decoded = decode_base32_secret(&cleaned)?;
    if decoded.is_empty() {
        return Err(LiteAuthError::InvalidSecret);
    }

    Ok(cleaned)
}

/// Decodes a Base32 string (with or without '=' padding) into zeroized key bytes.
pub fn decode_base32_secret(secret: &str) -> Result<Zeroizing<Vec<u8>>> {
    let cleaned = clean_base32_input(secret)?;
    let bytes = BASE32_NOPAD
        .decode(cleaned.as_bytes())
        .map_err(|_| LiteAuthError::InvalidSecret)?;
    if bytes.is_empty() {
        return Err(LiteAuthError::InvalidSecret);
    }

    Ok(Zeroizing::new(bytes))
}

/// Encodes raw secret bytes into unpadded uppercase RFC 4648 Base32.
pub fn encode_base32_secret(raw_bytes: &[u8]) -> Result<Zeroizing<String>> {
    if raw_bytes.is_empty() {
        return Err(LiteAuthError::InvalidSecret);
    }
    Ok(Zeroizing::new(BASE32_NOPAD.encode(raw_bytes)))
}

/// Computes an RFC 4226 HOTP code from raw key bytes.
pub fn generate_hotp_from_bytes(
    key: &[u8],
    counter: u64,
    algorithm: OtpAlgorithm,
    digits: u8,
) -> Result<String> {
    if key.is_empty() {
        return Err(LiteAuthError::InvalidSecret);
    }
    if digits != 6 && digits != 8 {
        return Err(LiteAuthError::InvalidInput(
            "OTP digits must be 6 or 8".into(),
        ));
    }

    let counter_bytes = counter.to_be_bytes();
    let digest: Zeroizing<Vec<u8>> = match algorithm {
        OtpAlgorithm::Sha1 => {
            let mut mac =
                Hmac::<Sha1>::new_from_slice(key).map_err(|_| LiteAuthError::CryptoError)?;
            mac.update(&counter_bytes);
            Zeroizing::new(mac.finalize().into_bytes().to_vec())
        }
        OtpAlgorithm::Sha256 => {
            let mut mac =
                Hmac::<Sha256>::new_from_slice(key).map_err(|_| LiteAuthError::CryptoError)?;
            mac.update(&counter_bytes);
            Zeroizing::new(mac.finalize().into_bytes().to_vec())
        }
        OtpAlgorithm::Sha512 => {
            let mut mac =
                Hmac::<Sha512>::new_from_slice(key).map_err(|_| LiteAuthError::CryptoError)?;
            mac.update(&counter_bytes);
            Zeroizing::new(mac.finalize().into_bytes().to_vec())
        }
    };

    let offset = (digest[digest.len() - 1] & 0x0f) as usize;
    let binary = ((u32::from(digest[offset]) & 0x7f) << 24)
        | (u32::from(digest[offset + 1]) << 16)
        | (u32::from(digest[offset + 2]) << 8)
        | u32::from(digest[offset + 3]);

    let modulo = 10_u32.pow(u32::from(digits));
    let otp = binary % modulo;

    Ok(format!("{otp:0width$}", width = usize::from(digits)))
}

/// Computes an RFC 4226 HOTP code from a Base32 secret.
pub fn generate_hotp(
    base32_secret: &str,
    counter: u64,
    algorithm: OtpAlgorithm,
    digits: u8,
) -> Result<String> {
    let key = decode_base32_secret(base32_secret)?;
    generate_hotp_from_bytes(&key, counter, algorithm, digits)
}

/// Computes an RFC 6238 TOTP snapshot with millisecond-accurate remaining countdown.
pub fn generate_totp_from_bytes(
    key: &[u8],
    unix_time_ms: u64,
    algorithm: OtpAlgorithm,
    digits: u8,
    period: u32,
) -> Result<TotpSnapshot> {
    validate_otp_params(OtpType::Totp, digits, period)?;
    let period_ms = u64::from(period) * 1_000;
    let time_step = unix_time_ms / period_ms;
    let elapsed_ms = unix_time_ms % period_ms;
    let remaining_ms = period_ms - elapsed_ms;

    let code = generate_hotp_from_bytes(key, time_step, algorithm, digits)?;
    Ok(TotpSnapshot {
        code,
        remaining_ms,
        period_ms,
        is_expiring: remaining_ms <= WARNING_THRESHOLD_MS,
    })
}

/// Computes an RFC 6238 TOTP snapshot from a Base32 secret.
pub fn generate_totp(
    base32_secret: &str,
    unix_time_ms: u64,
    algorithm: OtpAlgorithm,
    digits: u8,
    period: u32,
) -> Result<TotpSnapshot> {
    let key = decode_base32_secret(base32_secret)?;
    generate_totp_from_bytes(&key, unix_time_ms, algorithm, digits, period)
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 4226 Appendix D official test vectors (secret = "12345678901234567890")
    #[test]
    fn rfc4226_hotp_official_test_vectors() {
        let key = b"12345678901234567890";
        let expected = [
            "755224", "287082", "359152", "969429", "338314", "254676", "287922", "162583",
            "399871", "520489",
        ];
        for (counter, want) in expected.iter().enumerate() {
            let got = generate_hotp_from_bytes(key, counter as u64, OtpAlgorithm::Sha1, 6).unwrap();
            assert_eq!(got, *want, "RFC 4226 mismatch at counter={counter}");
        }
    }

    // RFC 6238 Appendix B official test vectors (8-digit, 30s period, SHA1 / SHA256 / SHA512)
    #[test]
    fn rfc6238_totp_official_test_vectors() {
        let key_sha1 = b"12345678901234567890";
        let key_sha256 = b"12345678901234567890123456789012";
        let key_sha512 = b"1234567890123456789012345678901234567890123456789012345678901234";

        let vectors: &[(u64, &str, &str, &str)] = &[
            (59, "94287082", "46119246", "90693936"),
            (1_111_111_109, "07081804", "68084774", "25091201"),
            (1_111_111_111, "14050471", "67062674", "99943326"),
            (1_234_567_890, "89005924", "91819424", "93441116"),
            (2_000_000_000, "69279037", "90698825", "38618901"),
            (20_000_000_000, "65353130", "77737706", "47863826"),
        ];

        for &(ts_sec, sha1_want, sha256_want, sha512_want) in vectors {
            let ts_ms = ts_sec * 1_000;
            let got_sha1 =
                generate_totp_from_bytes(key_sha1, ts_ms, OtpAlgorithm::Sha1, 8, 30).unwrap();
            let got_sha256 =
                generate_totp_from_bytes(key_sha256, ts_ms, OtpAlgorithm::Sha256, 8, 30).unwrap();
            let got_sha512 =
                generate_totp_from_bytes(key_sha512, ts_ms, OtpAlgorithm::Sha512, 8, 30).unwrap();

            assert_eq!(got_sha1.code, sha1_want, "SHA1 mismatch at t={ts_sec}");
            assert_eq!(
                got_sha256.code, sha256_want,
                "SHA256 mismatch at t={ts_sec}"
            );
            assert_eq!(
                got_sha512.code, sha512_want,
                "SHA512 mismatch at t={ts_sec}"
            );
        }
    }

    #[test]
    fn totp_boundary_timing_and_expiring_threshold() {
        let secret = "JBSWY3DPEHPK3PXP";
        // Exactly at step start: 30_000ms remaining, not expiring
        let start = generate_totp(secret, 60_000, OtpAlgorithm::Sha1, 6, 30).unwrap();
        assert_eq!(start.remaining_ms, 30_000);
        assert!(!start.is_expiring);

        // 5_001ms remaining -> not expiring yet
        let before_warn = generate_totp(secret, 84_999, OtpAlgorithm::Sha1, 6, 30).unwrap();
        assert_eq!(before_warn.remaining_ms, 5_001);
        assert!(!before_warn.is_expiring);
        assert_eq!(before_warn.code, start.code);

        // Exactly 5_000ms remaining -> expiring = true (<= 5s warning red)
        let at_warn = generate_totp(secret, 85_000, OtpAlgorithm::Sha1, 6, 30).unwrap();
        assert_eq!(at_warn.remaining_ms, 5_000);
        assert!(at_warn.is_expiring);
        assert_eq!(at_warn.code, start.code);

        // Last millisecond of window
        let last_ms = generate_totp(secret, 89_999, OtpAlgorithm::Sha1, 6, 30).unwrap();
        assert_eq!(last_ms.remaining_ms, 1);
        assert!(last_ms.is_expiring);
        assert_eq!(last_ms.code, start.code);

        // Next window ticks over cleanly
        let next_window = generate_totp(secret, 90_000, OtpAlgorithm::Sha1, 6, 30).unwrap();
        assert_eq!(next_window.remaining_ms, 30_000);
        assert!(!next_window.is_expiring);
    }

    #[test]
    fn base32_normalization_and_validation() {
        let normalized = normalize_base32_secret(" jbsw y3dp-ehpk 3pxp== ").unwrap();
        assert_eq!(normalized.as_str(), "JBSWY3DPEHPK3PXP");

        assert!(matches!(
            normalize_base32_secret(""),
            Err(LiteAuthError::InvalidSecret)
        ));
        assert!(matches!(
            normalize_base32_secret("   "),
            Err(LiteAuthError::InvalidSecret)
        ));
        assert!(matches!(
            normalize_base32_secret("INVALID!0189AAAA"),
            Err(LiteAuthError::InvalidSecretChars)
        ));
        // Embedded '=' is illegal
        assert!(matches!(
            normalize_base32_secret("JBSWY3DP=EHPK3PXP"),
            Err(LiteAuthError::InvalidSecretChars)
        ));
        // Valid Base32 chars but shorter than 16 chars (80 bits)
        assert!(matches!(
            normalize_base32_secret("JBSWY3DP"),
            Err(LiteAuthError::SecretTooShort)
        ));
        // Short after stripping trailing '=' padding
        assert!(matches!(
            normalize_base32_secret("JBSWY3DP========"),
            Err(LiteAuthError::SecretTooShort)
        ));
        // Legacy canonicalization still supports exporting/restoring shorter valid Base32 secrets
        assert_eq!(
            canonicalize_base32_secret("jbsw-y3dp====")
                .unwrap()
                .as_str(),
            "JBSWY3DP"
        );
    }

    #[test]
    fn invalid_otp_params_rejected() {
        assert!(validate_otp_params(OtpType::Totp, 7, 30).is_err());
        assert!(validate_otp_params(OtpType::Totp, 6, 0).is_err());
        assert!(validate_otp_params(OtpType::Totp, 6, 3601).is_err());
        assert!(validate_otp_params(OtpType::Totp, 6, 30).is_ok());
        assert!(validate_otp_params(OtpType::Totp, 8, 60).is_ok());
        assert!(validate_otp_params(OtpType::Hotp, 6, 0).is_ok());
    }
}
