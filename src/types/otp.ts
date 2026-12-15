export type OtpType = 'totp' | 'hotp';
export type OtpAlgorithm = 'SHA1' | 'SHA256' | 'SHA512';
export type ThemeMode = 'system' | 'light' | 'dark';
export type AuthMode = 'dpapi' | 'master_password';

export type ErrorCode =
  | 'INVALID_INPUT'
  | 'INVALID_SECRET'
  | 'INVALID_SECRET_CHARS'
  | 'SECRET_TOO_SHORT'
  | 'DUPLICATE_ACCOUNT'
  | 'INVALID_URI'
  | 'INVALID_MIGRATION_DATA'
  | 'QR_DECODE_FAILED'
  | 'QR_ENCODE_FAILED'
  | 'VAULT_LOCKED'
  | 'WRONG_PASSWORD'
  | 'VAULT_CORRUPTED'
  | 'UNSUPPORTED_SCHEMA_VERSION'
  | 'ACCOUNT_NOT_FOUND'
  | 'CRYPTO_ERROR'
  | 'IO_ERROR'
  | 'SYSTEM_ERROR';

export interface IpcError {
  code: ErrorCode;
  message: string;
}

export interface VaultSettings {
  theme: ThemeMode;
  always_on_top: boolean;
  close_to_tray: boolean;
  autostart: boolean;
  global_hotkey: string;
  clipboard_clear_seconds: number;
  auto_lock_minutes: number;
  lock_on_windows_lock: boolean;
  privacy_mask: boolean;
  anti_screen_capture: boolean;
  popup_sort_recent: boolean;
  tray_swap_clicks: boolean;
}

export interface VaultRecoveryNotice {
  recovered_at: number;
  account_count: number;
  message: string;
}

export interface VaultStatus {
  initialized: boolean;
  unlocked: boolean;
  corrupted?: boolean;
  corruption_message?: string | null;
  recovery_notice?: VaultRecoveryNotice | null;
  auth_mode: AuthMode;
  account_count: number;
  portable_mode: boolean;
  settings: VaultSettings;
}

export interface SkippedImportItem {
  index: number;
  issuer: string;
  name: string;
  reason: string;
}

export interface BatchImportResult {
  imported: AccountOtpView[];
  duplicate_count: number;
  skipped_invalid: SkippedImportItem[];
}

export interface ParseUriReport {
  accounts: ParsedAccountPreview[];
  skipped_invalid: SkippedImportItem[];
}

export interface AccountOtpView {
  id: string;
  issuer: string;
  name: string;
  note: string;
  otp_type: OtpType;
  algorithm: OtpAlgorithm;
  digits: number;
  period: number;
  counter: number;
  pinned: boolean;
  order: number;
  last_used_at: number;
  created_at: number;
  updated_at: number;
  code: string;
  remaining_ms: number;
  period_ms: number;
  is_expiring: boolean;
}

export interface AddAccountInput {
  issuer: string;
  name: string;
  note: string;
  secret: string;
  otp_type: OtpType;
  algorithm: OtpAlgorithm;
  digits: number;
  period: number;
  counter: number;
}

export interface UpdateAccountInput {
  id: string;
  issuer: string;
  name: string;
  note: string;
  pinned: boolean;
}

export interface ParsedAccountPreview {
  issuer: string;
  name: string;
  otp_type: OtpType;
  algorithm: OtpAlgorithm;
  digits: number;
  period: number;
  counter: number;
  secret: string;
}

export interface RevealedAccountSecret {
  id: string;
  secret: string;
  otpauth_uri: string;
  qr_svg: string;
}

export interface CopyOtpResult {
  copied: boolean;
  clear_after_seconds: number;
}

export interface ScreenCapturePreview {
  width: number;
  height: number;
  png_base64: string;
}

export interface ScreenRegion {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface SystemClockInfo {
  unix_ms: number;
}

export const DEFAULT_SETTINGS: VaultSettings = {
  theme: 'system',
  always_on_top: false,
  close_to_tray: true,
  autostart: false,
  global_hotkey: 'Ctrl+Shift+A',
  clipboard_clear_seconds: 30,
  auto_lock_minutes: 15,
  lock_on_windows_lock: true,
  privacy_mask: false,
  anti_screen_capture: false,
  popup_sort_recent: false,
  tray_swap_clicks: false,
};
