use serde::Serialize;
use thiserror::Error;

/// Structured, secret-safe error codes exposed across the core/UI boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    InvalidInput,
    InvalidSecret,
    InvalidSecretChars,
    SecretTooShort,
    DuplicateAccount,
    InvalidUri,
    InvalidMigrationData,
    QrDecodeFailed,
    ClipboardImportEmpty,
    QrEncodeFailed,
    VaultLocked,
    WrongPassword,
    VaultCorrupted,
    UnsupportedSchemaVersion,
    AccountNotFound,
    CryptoError,
    IoError,
    SystemError,
}

#[derive(Debug, Error)]
pub enum LiteAuthError {
    #[error("Invalid input: {0}")]
    InvalidInput(String),

    #[error("Invalid Base32 secret")]
    InvalidSecret,

    #[error("Secret contains invalid Base32 characters (only A-Z and 2-7 are allowed)")]
    InvalidSecretChars,

    #[error("Secret is too short (at least 16 Base32 characters / 80 bits required)")]
    SecretTooShort,

    #[error("This secret has already been added")]
    DuplicateAccount,

    #[error("Invalid otpauth URI: {0}")]
    InvalidUri(String),

    #[error("Invalid migration payload: {0}")]
    InvalidMigrationData(String),

    #[error("Failed to decode QR code: {0}")]
    QrDecodeFailed(String),

    #[error("Clipboard does not contain an authenticator link or QR image")]
    ClipboardImportEmpty,

    #[error("Failed to generate QR code: {0}")]
    QrEncodeFailed(String),

    #[error("Vault is locked")]
    VaultLocked,

    #[error("Invalid password or authentication failed")]
    WrongPassword,

    #[error("Vault data is corrupted or tampered")]
    VaultCorrupted,

    #[error("Unsupported vault schema version: {0}")]
    UnsupportedSchemaVersion(u32),

    #[error("Account not found")]
    AccountNotFound,

    #[error("Cryptographic operation failed")]
    CryptoError,

    #[error("Storage I/O failed: {0}")]
    IoError(String),

    #[error("System operation failed: {0}")]
    SystemError(String),
}

impl LiteAuthError {
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::InvalidInput(_) => ErrorCode::InvalidInput,
            Self::InvalidSecret => ErrorCode::InvalidSecret,
            Self::InvalidSecretChars => ErrorCode::InvalidSecretChars,
            Self::SecretTooShort => ErrorCode::SecretTooShort,
            Self::DuplicateAccount => ErrorCode::DuplicateAccount,
            Self::InvalidUri(_) => ErrorCode::InvalidUri,
            Self::InvalidMigrationData(_) => ErrorCode::InvalidMigrationData,
            Self::QrDecodeFailed(_) => ErrorCode::QrDecodeFailed,
            Self::ClipboardImportEmpty => ErrorCode::ClipboardImportEmpty,
            Self::QrEncodeFailed(_) => ErrorCode::QrEncodeFailed,
            Self::VaultLocked => ErrorCode::VaultLocked,
            Self::WrongPassword => ErrorCode::WrongPassword,
            Self::VaultCorrupted => ErrorCode::VaultCorrupted,
            Self::UnsupportedSchemaVersion(_) => ErrorCode::UnsupportedSchemaVersion,
            Self::AccountNotFound => ErrorCode::AccountNotFound,
            Self::CryptoError => ErrorCode::CryptoError,
            Self::IoError(_) => ErrorCode::IoError,
            Self::SystemError(_) => ErrorCode::SystemError,
        }
    }
}

/// Safe structured error payload returned to the UI layer (never contains secrets or OTP codes).
#[derive(Debug, Clone, Serialize)]
pub struct IpcError {
    pub code: ErrorCode,
    pub message: String,
}

impl From<LiteAuthError> for IpcError {
    fn from(err: LiteAuthError) -> Self {
        Self {
            code: err.code(),
            message: err.to_string(),
        }
    }
}

pub type Result<T> = std::result::Result<T, LiteAuthError>;
