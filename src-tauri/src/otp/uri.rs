use url::Url;
use zeroize::Zeroizing;

use crate::error::{LiteAuthError, Result};
use crate::otp::{
    normalize_base32_secret, validate_otp_params, OtpAlgorithm, OtpType, DEFAULT_DIGITS,
    DEFAULT_PERIOD,
};

const MAX_OTPAUTH_URI_LEN: usize = 4 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub struct ParsedOtpAccount {
    pub issuer: String,
    pub name: String,
    pub secret: Zeroizing<String>,
    pub otp_type: OtpType,
    pub algorithm: OtpAlgorithm,
    pub digits: u8,
    pub period: u32,
    pub counter: u64,
}

impl std::fmt::Debug for ParsedOtpAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParsedOtpAccount")
            .field("issuer", &self.issuer)
            .field("name", &self.name)
            .field("secret", &"[REDACTED]")
            .field("otp_type", &self.otp_type)
            .field("algorithm", &self.algorithm)
            .field("digits", &self.digits)
            .field("period", &self.period)
            .field("counter", &self.counter)
            .finish()
    }
}

/// Parses a standard `otpauth://totp/...` or `otpauth://hotp/...` URI.
pub fn parse_otpauth_uri(raw_uri: &str) -> Result<ParsedOtpAccount> {
    let trimmed = raw_uri.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_OTPAUTH_URI_LEN {
        return Err(LiteAuthError::InvalidUri(
            "URI is empty or exceeds maximum length".into(),
        ));
    }
    let parsed = Url::parse(trimmed)
        .map_err(|_| LiteAuthError::InvalidUri("Malformed URI syntax".into()))?;

    if !parsed.scheme().eq_ignore_ascii_case("otpauth") {
        return Err(LiteAuthError::InvalidUri(
            "URI scheme must be otpauth://".into(),
        ));
    }

    let otp_type = match parsed.host_str().map(str::to_ascii_lowercase).as_deref() {
        Some("totp") => OtpType::Totp,
        Some("hotp") => OtpType::Hotp,
        _ => {
            return Err(LiteAuthError::InvalidUri(
                "OTP type must be totp or hotp".into(),
            ));
        }
    };

    // Label path: "/Issuer:AccountName" or "/AccountName"
    let raw_label = parsed.path().trim_start_matches('/');
    let decoded_label = percent_decode(raw_label)?;
    let (label_issuer, label_name) = split_label(&decoded_label);

    let mut secret_param: Option<Zeroizing<String>> = None;
    let mut query_issuer: Option<String> = None;
    let mut algorithm = OtpAlgorithm::Sha1;
    let mut digits = DEFAULT_DIGITS;
    let mut period = DEFAULT_PERIOD;
    let mut counter: u64 = 0;
    let mut has_counter = false;

    for (key, value) in parsed.query_pairs() {
        match key.to_ascii_lowercase().as_str() {
            "secret" => secret_param = Some(Zeroizing::new(value.into_owned())),
            "issuer" => {
                let v = value.trim();
                if !v.is_empty() {
                    query_issuer = Some(v.to_string());
                }
            }
            "algorithm" => {
                algorithm = OtpAlgorithm::parse_str(&value)
                    .map_err(|_| LiteAuthError::InvalidUri("Unsupported algorithm".into()))?;
            }
            "digits" => {
                digits = value
                    .parse::<u8>()
                    .map_err(|_| LiteAuthError::InvalidUri("Invalid digits parameter".into()))?;
            }
            "period" => {
                period = value
                    .parse::<u32>()
                    .map_err(|_| LiteAuthError::InvalidUri("Invalid period parameter".into()))?;
            }
            "counter" => {
                counter = value
                    .parse::<u64>()
                    .map_err(|_| LiteAuthError::InvalidUri("Invalid counter parameter".into()))?;
                has_counter = true;
            }
            _ => {}
        }
    }

    if otp_type == OtpType::Hotp && !has_counter {
        return Err(LiteAuthError::InvalidUri(
            "HOTP URI requires counter parameter".into(),
        ));
    }

    validate_otp_params(otp_type, digits, period)?;

    let raw_secret =
        secret_param.ok_or_else(|| LiteAuthError::InvalidUri("Missing secret parameter".into()))?;
    let secret = normalize_base32_secret(&raw_secret)?;

    let issuer = query_issuer.unwrap_or(label_issuer);
    let name = if label_name.is_empty() {
        if issuer.is_empty() {
            "Untitled Account".to_string()
        } else {
            issuer.clone()
        }
    } else {
        label_name
    };

    Ok(ParsedOtpAccount {
        issuer,
        name,
        secret,
        otp_type,
        algorithm,
        digits,
        period,
        counter,
    })
}

/// Builds a standard `otpauth://` URI suitable for QR code export to other authenticators.
pub fn build_otpauth_uri(account: &ParsedOtpAccount) -> Result<Zeroizing<String>> {
    validate_otp_params(account.otp_type, account.digits, account.period)?;
    let normalized_secret = crate::otp::canonicalize_base32_secret(&account.secret)?;

    let host = match account.otp_type {
        OtpType::Totp => "totp",
        OtpType::Hotp => "hotp",
    };

    let label = if !account.issuer.trim().is_empty() && !account.name.trim().is_empty() {
        format!(
            "{}:{}",
            percent_encode_label(account.issuer.trim()),
            percent_encode_label(account.name.trim())
        )
    } else if !account.name.trim().is_empty() {
        percent_encode_label(account.name.trim())
    } else {
        percent_encode_label(account.issuer.trim())
    };

    let mut url = Url::parse(&format!("otpauth://{host}/{label}"))
        .map_err(|_| LiteAuthError::InvalidUri("Failed to construct otpauth URI".into()))?;

    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("secret", &normalized_secret);
        if !account.issuer.trim().is_empty() {
            pairs.append_pair("issuer", account.issuer.trim());
        }
        pairs.append_pair("algorithm", account.algorithm.as_uri_str());
        pairs.append_pair("digits", &account.digits.to_string());
        match account.otp_type {
            OtpType::Totp => {
                pairs.append_pair("period", &account.period.to_string());
            }
            OtpType::Hotp => {
                pairs.append_pair("counter", &account.counter.to_string());
            }
        }
    }

    Ok(Zeroizing::new(url.into()))
}

fn split_label(label: &str) -> (String, String) {
    if let Some((issuer, name)) = label.split_once(':') {
        (issuer.trim().to_string(), name.trim().to_string())
    } else {
        (String::new(), label.trim().to_string())
    }
}

fn percent_decode(input: &str) -> Result<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(LiteAuthError::InvalidUri("Invalid percent encoding".into()));
            }
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3])
                .map_err(|_| LiteAuthError::InvalidUri("Invalid percent encoding".into()))?;
            let val = u8::from_str_radix(hex, 16)
                .map_err(|_| LiteAuthError::InvalidUri("Invalid percent encoding".into()))?;
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| LiteAuthError::InvalidUri("Label is not valid UTF-8".into()))
}

fn percent_encode_label(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        let is_unreserved =
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'@' | b'+');
        if is_unreserved {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_standard_totp_uri_and_roundtrip() {
        let raw = "otpauth://totp/GitHub:alice%40example.com?secret=JBSWY3DPEHPK3PXP&issuer=GitHub&algorithm=SHA256&digits=8&period=60";
        let parsed = parse_otpauth_uri(raw).unwrap();
        assert_eq!(parsed.issuer, "GitHub");
        assert_eq!(parsed.name, "alice@example.com");
        assert_eq!(parsed.secret.as_str(), "JBSWY3DPEHPK3PXP");
        assert_eq!(parsed.otp_type, OtpType::Totp);
        assert_eq!(parsed.algorithm, OtpAlgorithm::Sha256);
        assert_eq!(parsed.digits, 8);
        assert_eq!(parsed.period, 60);

        let rebuilt = build_otpauth_uri(&parsed).unwrap();
        let reparsed = parse_otpauth_uri(&rebuilt).unwrap();
        assert_eq!(reparsed, parsed);
    }

    #[test]
    fn parse_hotp_uri_requires_counter() {
        let missing = "otpauth://hotp/Test:user?secret=JBSWY3DPEHPK3PXP";
        assert!(parse_otpauth_uri(missing).is_err());

        let valid = "otpauth://hotp/Test:user?secret=JBSWY3DPEHPK3PXP&counter=42";
        let parsed = parse_otpauth_uri(valid).unwrap();
        assert_eq!(parsed.otp_type, OtpType::Hotp);
        assert_eq!(parsed.counter, 42);
    }

    #[test]
    fn reject_invalid_uris() {
        assert!(parse_otpauth_uri("https://example.com").is_err());
        assert!(parse_otpauth_uri("otpauth://unknown/a?secret=JBSWY3DPEHPK3PXP").is_err());
        assert!(parse_otpauth_uri("otpauth://totp/a?secret=BAD!SECRET").is_err());
        assert!(parse_otpauth_uri("otpauth://totp/a?secret=JBSWY3DPEHPK3PXP&digits=7").is_err());
        assert!(parse_otpauth_uri("otpauth://totp/a?secret=JBSWY3DPEHPK3PXP&period=0").is_err());
    }
}
