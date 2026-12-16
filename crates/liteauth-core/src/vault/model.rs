use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::otp::{OtpAlgorithm, OtpType, DEFAULT_DIGITS, DEFAULT_PERIOD};

pub const CURRENT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    Dpapi,
    MasterPassword,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VaultSettings {
    pub theme: ThemeMode,
    pub always_on_top: bool,
    pub close_to_tray: bool,
    pub autostart: bool,
    pub global_hotkey: String,
    pub clipboard_clear_seconds: u32,
    pub auto_lock_minutes: u32,
    pub lock_on_windows_lock: bool,
    pub privacy_mask: bool,
    pub anti_screen_capture: bool,
    pub popup_sort_recent: bool,
    pub tray_swap_clicks: bool,
}

impl Default for VaultSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            always_on_top: false,
            close_to_tray: true,
            autostart: false,
            global_hotkey: "Ctrl+Shift+A".to_string(),
            clipboard_clear_seconds: 30,
            auto_lock_minutes: 15,
            lock_on_windows_lock: true,
            privacy_mask: false,
            anti_screen_capture: false,
            popup_sort_recent: false,
            tray_swap_clicks: false,
        }
    }
}

/// Sensitive account record persisted ONLY inside the encrypted Vault payload.
/// Automatically zeroizes its secret buffer when dropped.
#[derive(Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct AccountRecord {
    #[zeroize(skip)]
    pub id: String,
    #[zeroize(skip)]
    pub issuer: String,
    #[zeroize(skip)]
    pub name: String,
    #[zeroize(skip)]
    pub note: String,
    pub secret: String,
    #[zeroize(skip)]
    pub otp_type: OtpType,
    #[zeroize(skip)]
    pub algorithm: OtpAlgorithm,
    #[zeroize(skip)]
    pub digits: u8,
    #[zeroize(skip)]
    pub period: u32,
    #[zeroize(skip)]
    pub counter: u64,
    #[zeroize(skip)]
    pub pinned: bool,
    #[zeroize(skip)]
    pub order: i64,
    #[zeroize(skip)]
    #[serde(default)]
    pub last_used_at: u64,
    #[zeroize(skip)]
    pub created_at: u64,
    #[zeroize(skip)]
    pub updated_at: u64,
}

impl std::fmt::Debug for AccountRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountRecord")
            .field("id", &self.id)
            .field("issuer", &self.issuer)
            .field("name", &self.name)
            .field("secret", &"[REDACTED]")
            .field("otp_type", &self.otp_type)
            .field("algorithm", &self.algorithm)
            .field("digits", &self.digits)
            .field("period", &self.period)
            .field("pinned", &self.pinned)
            .field("order", &self.order)
            .finish()
    }
}

/// Top-level decrypted Vault structure (matching PRD Section 5 schema).
#[derive(Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct VaultData {
    #[zeroize(skip)]
    pub schema_version: u32,
    pub accounts: Vec<AccountRecord>,
    #[zeroize(skip)]
    #[serde(default)]
    pub settings: VaultSettings,
}

impl Default for VaultData {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            accounts: Vec::new(),
            settings: VaultSettings::default(),
        }
    }
}

/// Safe frontend DTO: carries metadata and live OTP code, NEVER the Base32 secret.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct AccountOtpView {
    pub id: String,
    pub issuer: String,
    pub name: String,
    pub note: String,
    pub otp_type: OtpType,
    pub algorithm: OtpAlgorithm,
    pub digits: u8,
    pub period: u32,
    pub counter: u64,
    pub pinned: bool,
    pub order: i64,
    pub last_used_at: u64,
    pub created_at: u64,
    pub updated_at: u64,
    pub code: String,
    pub remaining_ms: u64,
    pub period_ms: u64,
    pub is_expiring: bool,
}

impl std::fmt::Debug for AccountOtpView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountOtpView")
            .field("id", &self.id)
            .field("issuer", &self.issuer)
            .field("name", &self.name)
            .field("otp_type", &self.otp_type)
            .field("code", &"[REDACTED]")
            .finish()
    }
}

/// Input payload for adding a new 2FA account.
/// Automatically zeroizes its secret buffer when dropped.
#[derive(Clone, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct AddAccountInput {
    #[zeroize(skip)]
    #[serde(default)]
    pub issuer: String,
    #[zeroize(skip)]
    pub name: String,
    #[zeroize(skip)]
    #[serde(default)]
    pub note: String,
    pub secret: String,
    #[zeroize(skip)]
    #[serde(default)]
    pub otp_type: OtpType,
    #[zeroize(skip)]
    #[serde(default)]
    pub algorithm: OtpAlgorithm,
    #[zeroize(skip)]
    #[serde(default = "default_digits")]
    pub digits: u8,
    #[zeroize(skip)]
    #[serde(default = "default_period")]
    pub period: u32,
    #[zeroize(skip)]
    #[serde(default)]
    pub counter: u64,
}

impl std::fmt::Debug for AddAccountInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AddAccountInput")
            .field("issuer", &self.issuer)
            .field("name", &self.name)
            .field("secret", &"[REDACTED]")
            .field("otp_type", &self.otp_type)
            .field("algorithm", &self.algorithm)
            .field("digits", &self.digits)
            .field("period", &self.period)
            .finish()
    }
}

fn default_digits() -> u8 {
    DEFAULT_DIGITS
}

fn default_period() -> u32 {
    DEFAULT_PERIOD
}

/// Metadata-only update patch (explicitly excludes secret & OTP parameters).
#[derive(Debug, Clone, Deserialize)]
pub struct UpdateAccountInput {
    pub id: String,
    pub issuer: String,
    pub name: String,
    pub note: String,
    pub pinned: bool,
}

/// Notice surfaced to the UI when the vault had to be recovered from `.bak`
/// because the primary `vault.dat` was missing or corrupted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VaultRecoveryNotice {
    pub recovered_at: u64,
    pub account_count: usize,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct VaultStatus {
    pub initialized: bool,
    pub unlocked: bool,
    pub corrupted: bool,
    pub corruption_message: Option<String>,
    pub recovery_notice: Option<VaultRecoveryNotice>,
    pub auth_mode: AuthMode,
    pub account_count: usize,
    pub portable_mode: bool,
    pub settings: VaultSettings,
}

/// Details about a single invalid entry skipped during batch or migration import.
/// Never includes secret material.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkippedImportItem {
    /// 1-based index in the source batch or migration payload.
    pub index: usize,
    pub issuer: String,
    pub name: String,
    pub reason: String,
}

/// Result summary for a batch account import with optional invalid-entry skipping.
#[derive(Debug, Clone, Serialize)]
pub struct BatchImportResult {
    pub imported: Vec<AccountOtpView>,
    pub duplicate_count: usize,
    pub skipped_invalid: Vec<SkippedImportItem>,
}

/// Secret export response returned ONLY after explicit user confirmation (+ password verification).
#[derive(Clone, Serialize, Zeroize, ZeroizeOnDrop)]
pub struct RevealedAccountSecret {
    #[zeroize(skip)]
    pub id: String,
    pub secret: String,
    pub otpauth_uri: String,
    pub qr_svg: String,
}
