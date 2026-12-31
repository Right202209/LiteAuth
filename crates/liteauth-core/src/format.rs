use zeroize::Zeroizing;

use crate::error::{ErrorCode, IpcError};
use crate::vault::model::AccountOtpView;

pub const WARNING_THRESHOLD_MS: u64 = 5_000;
pub const MIN_BASE32_SECRET_CHARS: usize = 16;

/// Formats an OTP code into Google Authenticator digit groups:
/// 6 digits -> "XXX XXX", 8 digits -> "XXXX XXXX".
/// Supports privacy mask ("••• •••" / "•••• ••••").
pub fn format_otp_code(code: &str, masked: bool) -> String {
    let digits: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if masked {
        return if digits.len() >= 8 {
            "•••• ••••".to_string()
        } else {
            "••• •••".to_string()
        };
    }
    if digits.len() == 6 {
        return format!("{} {}", &digits[..3], &digits[3..]);
    }
    if digits.len() == 8 {
        return format!("{} {}", &digits[..4], &digits[4..]);
    }
    digits
}

/// Unified account title rule (PRD 3.2):
/// Both issuer & name -> "Issuer (Name)"
/// Only one present -> that value directly
pub fn format_account_title(issuer: &str, name: &str) -> String {
    let clean_issuer = issuer.trim();
    let clean_name = name.trim();
    if !clean_issuer.is_empty() && !clean_name.is_empty() {
        format!("{clean_issuer} ({clean_name})")
    } else if !clean_issuer.is_empty() {
        clean_issuer.to_string()
    } else if !clean_name.is_empty() {
        clean_name.to_string()
    } else {
        "未命名账号".to_string()
    }
}

/// Case-insensitive search across issuer, account name, and note.
pub fn filter_accounts<'a>(accounts: &'a [AccountOtpView], query: &str) -> Vec<&'a AccountOtpView> {
    let normalized = query.trim().to_lowercase();
    if normalized.is_empty() {
        return accounts.iter().collect();
    }
    accounts
        .iter()
        .filter(|acc| {
            let haystack = format!("{} {} {}", acc.issuer, acc.name, acc.note).to_lowercase();
            haystack.contains(&normalized)
        })
        .collect()
}

/// Normalizes Base32 secret input in the UI (strips spaces/hyphens, uppercases).
pub fn normalize_secret_preview(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// Immediate UI validation feedback for Base32 secrets matching core vault rules
/// (distinguishes illegal characters vs length < 16 chars / 80 bits).
pub fn validate_base32_secret_input(raw: &str) -> Option<&'static str> {
    let normalized = Zeroizing::new(normalize_secret_preview(raw));
    let unpadded = normalized.trim_end_matches('=');
    if unpadded.is_empty() {
        return Some("请填写有效的 Base32 密钥");
    }
    if !unpadded
        .bytes()
        .all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b))
    {
        return Some("密钥包含非法字符（仅允许 Base32 字符 A-Z 与 2-7）");
    }
    if unpadded.len() < MIN_BASE32_SECRET_CHARS {
        return Some("密钥太短（去除填充后至少需要 16 位有效字符 / 80 bit）");
    }
    None
}

/// Sorts accounts for the tray quick-search popup:
/// - `sort_recent = true`: most recently copied first (`last_used_at` desc), then pinned & manual order.
/// - `sort_recent = false`: strictly follows main window order (pinned, then manual order).
pub fn sort_accounts_for_popup(
    accounts: &[AccountOtpView],
    sort_recent: bool,
) -> Vec<AccountOtpView> {
    let mut sorted = accounts.to_vec();
    sorted.sort_by(|a, b| {
        if sort_recent && b.last_used_at != a.last_used_at {
            return b.last_used_at.cmp(&a.last_used_at);
        }
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| a.order.cmp(&b.order))
            .then_with(|| a.created_at.cmp(&b.created_at))
    });
    sorted
}

/// Maps structured error codes to safe, localized Chinese UI messages (never exposes secrets).
pub fn format_error_message(err: &IpcError) -> String {
    if matches!(
        err.code,
        ErrorCode::InvalidInput | ErrorCode::InvalidMigrationData
    ) && err.message.contains("第 ")
    {
        let stripped = err
            .message
            .strip_prefix("Invalid input: ")
            .or_else(|| err.message.strip_prefix("Invalid migration payload: "))
            .unwrap_or(&err.message);
        return stripped.to_string();
    }

    match err.code {
        ErrorCode::InvalidInput => "输入参数无效，请检查后重试",
        ErrorCode::InvalidSecret => "Base32 密钥格式无效（仅允许 A-Z 与 2-7）",
        ErrorCode::InvalidSecretChars => "密钥包含非法字符（仅允许 Base32 字符 A-Z 与 2-7）",
        ErrorCode::SecretTooShort => "密钥太短（去除填充后至少需要 16 位有效字符 / 80 bit）",
        ErrorCode::DuplicateAccount => "这个密钥已经添加过了",
        ErrorCode::InvalidUri => "无法解析该 otpauth:// 链接，请检查格式",
        ErrorCode::InvalidMigrationData => "无法解析 Google Authenticator 迁移数据",
        ErrorCode::QrDecodeFailed => "未能从图片中识别到有效的 2FA 二维码",
        ErrorCode::ClipboardImportEmpty => "请先复制 2FA 二维码图片或 otpauth 链接",
        ErrorCode::QrEncodeFailed => "生成二维码失败",
        ErrorCode::VaultLocked => "应用已锁定，请先解锁",
        ErrorCode::WrongPassword => "密码错误，请重试",
        ErrorCode::VaultCorrupted => "本地数据校验失败或文件已损坏",
        ErrorCode::UnsupportedSchemaVersion => "数据文件版本高于当前客户端，请升级 LiteAuth",
        ErrorCode::AccountNotFound => "未找到指定账号",
        ErrorCode::CryptoError => "加密处理失败",
        ErrorCode::IoError => "读写本地文件失败",
        ErrorCode::SystemError => "系统操作失败",
    }
    .to_string()
}

/// Computes live countdown remaining milliseconds & expiring state for a TOTP account.
pub fn compute_totp_countdown(period_secs: u32, now_ms: u64) -> (u64, u64, bool) {
    let period_ms = u64::from(period_secs.max(1)) * 1_000;
    let elapsed_in_period = now_ms % period_ms;
    let remaining_ms = period_ms.saturating_sub(elapsed_in_period);
    let is_expiring = remaining_ms <= WARNING_THRESHOLD_MS;
    (remaining_ms, period_ms, is_expiring)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::otp::{OtpAlgorithm, OtpType};

    fn sample_accounts() -> Vec<AccountOtpView> {
        vec![
            AccountOtpView {
                id: "1".into(),
                issuer: "GitHub".into(),
                name: "alice@example.com".into(),
                note: "个人主号".into(),
                otp_type: OtpType::Totp,
                algorithm: OtpAlgorithm::Sha1,
                digits: 6,
                period: 30,
                counter: 0,
                pinned: false,
                order: 0,
                last_used_at: 100,
                created_at: 1,
                updated_at: 1,
                code: "482910".into(),
                remaining_ms: 18_000,
                period_ms: 30_000,
                is_expiring: false,
            },
            AccountOtpView {
                id: "2".into(),
                issuer: "AWS".into(),
                name: "prod-root".into(),
                note: "线上集群".into(),
                otp_type: OtpType::Totp,
                algorithm: OtpAlgorithm::Sha1,
                digits: 6,
                period: 30,
                counter: 0,
                pinned: false,
                order: 1,
                last_used_at: 500,
                created_at: 2,
                updated_at: 2,
                code: "114829".into(),
                remaining_ms: 18_000,
                period_ms: 30_000,
                is_expiring: false,
            },
        ]
    }

    #[test]
    fn formats_otp_codes_and_privacy_masks() {
        assert_eq!(format_otp_code("482910", false), "482 910");
        assert_eq!(format_otp_code("12345678", false), "1234 5678");
        assert_eq!(format_otp_code("482 910", false), "482 910");
        assert_eq!(format_otp_code("482910", true), "••• •••");
        assert_eq!(format_otp_code("12345678", true), "•••• ••••");
    }

    #[test]
    fn formats_account_titles() {
        assert_eq!(
            format_account_title("GitHub", "alice@example.com"),
            "GitHub (alice@example.com)"
        );
        assert_eq!(format_account_title("", "AWS Production"), "AWS Production");
        assert_eq!(format_account_title("Google", ""), "Google");
        assert_eq!(format_account_title(" ", " "), "未命名账号");
    }

    #[test]
    fn filters_and_sorts_accounts() {
        let sample = sample_accounts();
        assert_eq!(filter_accounts(&sample, "").len(), 2);
        assert_eq!(filter_accounts(&sample, "github").len(), 1);
        assert_eq!(filter_accounts(&sample, "PROD-ROOT").len(), 1);
        assert_eq!(filter_accounts(&sample, "线上").len(), 1);
        assert_eq!(filter_accounts(&sample, "nonexistent").len(), 0);

        let manual: Vec<String> = sort_accounts_for_popup(&sample, false)
            .into_iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(manual, vec!["1", "2"]);

        let recent: Vec<String> = sort_accounts_for_popup(&sample, true)
            .into_iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(recent, vec!["2", "1"]);
    }

    #[test]
    fn validates_base32_and_maps_error_codes() {
        assert_eq!(
            normalize_secret_preview(" jbsw-y3dp ehpk 3pxp "),
            "JBSWY3DPEHPK3PXP"
        );
        assert!(validate_base32_secret_input("JBSW Y3DP-EHPK 3PXP==").is_none());
        assert!(validate_base32_secret_input("INVALID!0189AAAA")
            .unwrap()
            .contains("非法字符"));
        assert!(validate_base32_secret_input("JBSWY3DP")
            .unwrap()
            .contains("密钥太短"));

        assert!(format_error_message(&IpcError {
            code: ErrorCode::InvalidSecretChars,
            message: "raw".into(),
        })
        .contains("非法字符"));
        assert!(format_error_message(&IpcError {
            code: ErrorCode::InvalidInput,
            message: "Invalid input: 第 2 条（GitHub）：密钥太短".into(),
        })
        .starts_with("第 2 条"));
    }

    #[test]
    fn computes_totp_countdown_and_warning_threshold() {
        let (rem, period_ms, expiring) = compute_totp_countdown(30, 26_000);
        assert_eq!(period_ms, 30_000);
        assert_eq!(rem, 4_000);
        assert!(expiring);

        let (rem2, _, expiring2) = compute_totp_countdown(30, 10_000);
        assert_eq!(rem2, 20_000);
        assert!(!expiring2);
    }
}
