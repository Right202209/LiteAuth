use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use data_encoding::BASE64;
use serde::Serialize;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::error::{IpcError, LiteAuthError, Result};
use crate::otp::migration::{parse_migration_uri, parse_migration_uri_detailed};
use crate::otp::uri::{parse_otpauth_uri, ParsedOtpAccount};
use crate::qr::{
    capture_virtual_screen_png, capture_virtual_screen_raw_png, decode_qr_from_cropped_png,
    decode_qr_from_image_bytes, decode_qr_from_rgba, parse_qr_payloads_to_accounts,
    ScreenCapturePreview, ScreenRegion,
};
use crate::system::clipboard::{default_clipboard_backend, ClipboardBackend, ClipboardManager};
use crate::system::prefs::{AppPrefs, PrefsStore};
use crate::system::window_geometry::WindowGeometry;
use crate::vault::crypto::{default_key_protector, KdfParams, KeyProtector};
use crate::vault::model::{
    AccountOtpView, AddAccountInput, AuthMode, BatchImportResult, RevealedAccountSecret,
    SkippedImportItem, UpdateAccountInput, VaultSettings, VaultStatus,
};
use crate::vault::service::{current_unix_ms, VaultService};
use crate::vault::storage::{detect_runtime_paths, VaultStorage};

const MAX_QR_BASE64_LEN: usize = 28 * 1024 * 1024;
const MAX_BACKUP_BASE64_LEN: usize = 90 * 1024 * 1024;
const MAX_PLAIN_CLIPBOARD_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct ParseUriReport {
    pub accounts: Vec<ParsedAccountPreview>,
    pub skipped_invalid: Vec<SkippedImportItem>,
}

#[derive(Clone, Serialize, Zeroize, ZeroizeOnDrop)]
pub struct ParsedAccountPreview {
    #[zeroize(skip)]
    pub issuer: String,
    #[zeroize(skip)]
    pub name: String,
    #[zeroize(skip)]
    pub otp_type: crate::otp::OtpType,
    #[zeroize(skip)]
    pub algorithm: crate::otp::OtpAlgorithm,
    #[zeroize(skip)]
    pub digits: u8,
    #[zeroize(skip)]
    pub period: u32,
    #[zeroize(skip)]
    pub counter: u64,
    /// Passed back to `add_account` only when user confirms adding from parsed preview.
    pub secret: String,
}

impl std::fmt::Debug for ParsedAccountPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParsedAccountPreview")
            .field("issuer", &self.issuer)
            .field("name", &self.name)
            .field("otp_type", &self.otp_type)
            .field("secret", &"[REDACTED]")
            .finish()
    }
}

impl From<ParsedOtpAccount> for ParsedAccountPreview {
    fn from(acc: ParsedOtpAccount) -> Self {
        Self {
            issuer: acc.issuer,
            name: acc.name,
            otp_type: acc.otp_type,
            algorithm: acc.algorithm,
            digits: acc.digits,
            period: acc.period,
            counter: acc.counter,
            secret: (*acc.secret).clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CopyOtpResult {
    pub copied: bool,
    pub clear_after_seconds: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemClockInfo {
    pub unix_ms: u64,
}

/// Core thread-safe application state shared across UI views and desktop shell handlers.
pub struct AppState {
    vault: Mutex<VaultService>,
    clipboard: ClipboardManager,
    prefs_store: PrefsStore,
    prefs: Mutex<AppPrefs>,
    pending_snip_png: Mutex<Option<Zeroizing<Vec<u8>>>>,
    last_activity_ms: Mutex<u64>,
    lock_broadcast_pending: AtomicBool,
    popup_blur_hidden_at: Mutex<Option<Instant>>,
}

impl AppState {
    pub fn new_default() -> Result<Self> {
        let paths = detect_runtime_paths()?;
        Self::new_with_full_deps(
            VaultStorage::new(paths.vault_path),
            PrefsStore::new(paths.prefs_path),
            paths.portable_mode,
            default_key_protector(),
            KdfParams::default(),
            default_clipboard_backend(),
        )
    }

    pub fn new_with_deps(
        storage: VaultStorage,
        protector: Box<dyn KeyProtector>,
        kdf_params: KdfParams,
        clipboard_backend: Arc<dyn ClipboardBackend>,
    ) -> Result<Self> {
        let prefs_path = storage
            .vault_path()
            .parent()
            .map(|p| p.join("prefs.json"))
            .unwrap_or_else(|| std::path::PathBuf::from("prefs.json"));
        Self::new_with_full_deps(
            storage,
            PrefsStore::new(prefs_path),
            false,
            protector,
            kdf_params,
            clipboard_backend,
        )
    }

    pub fn new_with_full_deps(
        storage: VaultStorage,
        prefs_store: PrefsStore,
        portable_mode: bool,
        protector: Box<dyn KeyProtector>,
        kdf_params: KdfParams,
        clipboard_backend: Arc<dyn ClipboardBackend>,
    ) -> Result<Self> {
        let service =
            VaultService::new_with_portable_mode(storage, protector, kdf_params, portable_mode)?;
        let mut prefs = prefs_store.load();
        let status = service.status();
        if status.unlocked {
            prefs.sync_from_vault_settings(&status.settings);
        }
        Ok(Self {
            vault: Mutex::new(service),
            clipboard: ClipboardManager::new(clipboard_backend),
            prefs_store,
            prefs: Mutex::new(prefs),
            pending_snip_png: Mutex::new(None),
            last_activity_ms: Mutex::new(current_unix_ms()),
            lock_broadcast_pending: AtomicBool::new(false),
            popup_blur_hidden_at: Mutex::new(None),
        })
    }

    pub fn get_prefs(&self) -> AppPrefs {
        self.prefs
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| AppPrefs::default())
    }

    /// Updates main window geometry in memory without blocking the UI thread on disk fsync.
    pub fn cache_main_window_geometry(&self, geo: WindowGeometry) {
        if let Ok(mut guard) = self.prefs.lock() {
            guard.main_window = Some(geo);
        }
    }

    /// Updates main window geometry and atomically flushes `prefs.json` under the prefs lock
    /// so concurrent updates can never overwrite newer preferences out of order.
    pub fn save_main_window_geometry(&self, geo: WindowGeometry) {
        if let Ok(mut guard) = self.prefs.lock() {
            guard.main_window = Some(geo);
            let _ = self.prefs_store.save(&guard);
        }
    }

    /// Atomically flushes current cached preferences to `prefs.json`.
    pub fn flush_prefs(&self) {
        if let Ok(guard) = self.prefs.lock() {
            let _ = self.prefs_store.save(&guard);
        }
    }

    fn sync_prefs_from_settings(&self, settings: &VaultSettings) {
        if let Ok(mut guard) = self.prefs.lock() {
            guard.sync_from_vault_settings(settings);
            let _ = self.prefs_store.save(&guard);
        }
    }

    pub fn mark_popup_blur_hidden(&self) {
        if let Ok(mut guard) = self.popup_blur_hidden_at.lock() {
            *guard = Some(Instant::now());
        }
    }

    pub fn was_popup_recently_blur_hidden(&self, window: Duration) -> bool {
        if let Ok(mut guard) = self.popup_blur_hidden_at.lock() {
            if let Some(ts) = guard.take() {
                return ts.elapsed() <= window;
            }
        }
        false
    }

    /// Returns true once if any lock transition occurred since the last check,
    /// ensuring silent idle locks always broadcast `vault-locked` to all windows.
    pub fn take_pending_lock_broadcast(&self) -> bool {
        self.lock_broadcast_pending.swap(false, Ordering::SeqCst)
    }

    pub fn is_vault_unlocked(&self) -> bool {
        self.check_and_enforce_idle_lock();
        self.vault.lock().map(|v| v.is_unlocked()).unwrap_or(false)
    }

    pub fn touch_activity(&self) {
        if let Ok(mut guard) = self.last_activity_ms.lock() {
            *guard = current_unix_ms();
        }
    }

    /// Checks whether the vault has exceeded its configured idle auto-lock timeout
    /// and locks it atomically under the vault mutex if so. Returns true if it transitioned to locked.
    pub fn check_and_enforce_idle_lock(&self) -> bool {
        let locked = {
            let Ok(mut vault) = self.vault.lock() else {
                return false;
            };
            let st = vault.status();
            if !st.unlocked
                || st.auth_mode != AuthMode::MasterPassword
                || st.settings.auto_lock_minutes == 0
            {
                false
            } else {
                let now_ms = current_unix_ms();
                let last_ms = self.last_activity_ms.lock().map(|g| *g).unwrap_or(now_ms);
                let timeout_ms = u64::from(st.settings.auto_lock_minutes) * 60_000;
                if now_ms.saturating_sub(last_ms) >= timeout_ms {
                    let _ = vault.lock();
                    self.lock_broadcast_pending.store(true, Ordering::SeqCst);
                    true
                } else {
                    false
                }
            }
        };
        if locked {
            if let Ok(mut snip) = self.pending_snip_png.lock() {
                *snip = None;
            }
            let _ = self.clipboard.clear_if_still_sensitive();
        }
        locked
    }

    pub fn should_lock_on_windows_lock(&self) -> bool {
        let Ok(vault) = self.vault.lock() else {
            return false;
        };
        let st = vault.status();
        st.unlocked && st.auth_mode == AuthMode::MasterPassword && st.settings.lock_on_windows_lock
    }

    pub fn get_vault_status(&self) -> std::result::Result<VaultStatus, IpcError> {
        self.check_and_enforce_idle_lock();
        let vault = self.lock_vault_mutex()?;
        let mut status = vault.status();
        if !status.unlocked {
            self.get_prefs()
                .apply_to_locked_settings(&mut status.settings);
        }
        Ok(status)
    }

    pub fn unlock_vault(
        &self,
        password: Option<String>,
    ) -> std::result::Result<VaultStatus, IpcError> {
        let password = password.map(Zeroizing::new);
        let status = {
            let mut vault = self.lock_vault_mutex()?;
            let st = match password.as_deref() {
                Some(pw) => vault.unlock_with_password(pw).map_err(IpcError::from)?,
                None => vault.unlock_dpapi().map_err(IpcError::from)?,
            };
            if st.unlocked {
                // Update activity timestamp and clear stale lock broadcast BEFORE releasing `vault`
                // so the background idle monitor can never race and immediately re-lock.
                self.touch_activity();
                self.lock_broadcast_pending.store(false, Ordering::SeqCst);
            }
            st
        };
        if status.unlocked {
            self.sync_prefs_from_settings(&status.settings);
        }
        Ok(status)
    }

    pub fn lock_vault(&self) -> std::result::Result<VaultStatus, IpcError> {
        let mut vault = self.lock_vault_mutex()?;
        let mut status = vault.lock();
        self.get_prefs()
            .apply_to_locked_settings(&mut status.settings);
        if let Ok(mut snip) = self.pending_snip_png.lock() {
            *snip = None;
        }
        let _ = self.clipboard.clear_if_still_sensitive();
        Ok(status)
    }

    pub fn clear_clipboard_if_sensitive(&self) -> std::result::Result<bool, IpcError> {
        self.clipboard
            .clear_if_still_sensitive()
            .map_err(IpcError::from)
    }

    pub fn list_accounts(&self) -> std::result::Result<Vec<AccountOtpView>, IpcError> {
        self.check_and_enforce_idle_lock();
        let vault = self.lock_vault_mutex()?;
        vault
            .list_accounts(current_unix_ms())
            .map_err(IpcError::from)
    }

    pub fn list_quick_accounts(&self) -> std::result::Result<Vec<AccountOtpView>, IpcError> {
        self.check_and_enforce_idle_lock();
        let vault = self.lock_vault_mutex()?;
        let sort_recent = vault.status().settings.popup_sort_recent;
        vault
            .list_accounts_sorted(current_unix_ms(), sort_recent)
            .map_err(IpcError::from)
    }

    pub fn add_account(
        &self,
        input: AddAccountInput,
    ) -> std::result::Result<AccountOtpView, IpcError> {
        self.check_and_enforce_idle_lock();
        self.touch_activity();
        let mut vault = self.lock_vault_mutex()?;
        vault
            .add_account(input, current_unix_ms())
            .map_err(IpcError::from)
    }

    pub fn add_accounts_batch(
        &self,
        inputs: Vec<AddAccountInput>,
    ) -> std::result::Result<Vec<AccountOtpView>, IpcError> {
        self.check_and_enforce_idle_lock();
        self.touch_activity();
        let mut vault = self.lock_vault_mutex()?;
        vault
            .add_accounts_batch(inputs, current_unix_ms())
            .map_err(IpcError::from)
    }

    pub fn add_accounts_batch_detailed(
        &self,
        inputs: Vec<AddAccountInput>,
        skip_invalid: bool,
    ) -> std::result::Result<BatchImportResult, IpcError> {
        self.check_and_enforce_idle_lock();
        self.touch_activity();
        let mut vault = self.lock_vault_mutex()?;
        vault
            .add_accounts_batch_with_options(inputs, skip_invalid, current_unix_ms())
            .map_err(IpcError::from)
    }

    pub fn dismiss_recovery_notice(&self) -> std::result::Result<(), IpcError> {
        let mut vault = self.lock_vault_mutex()?;
        vault.dismiss_recovery_notice();
        Ok(())
    }

    pub fn reset_corrupted_vault(&self) -> std::result::Result<VaultStatus, IpcError> {
        let status = {
            let mut vault = self.lock_vault_mutex()?;
            vault.reset_corrupted_vault().map_err(IpcError::from)?
        };
        if status.unlocked {
            self.sync_prefs_from_settings(&status.settings);
        }
        self.touch_activity();
        Ok(status)
    }

    pub fn recover_vault_from_backup_bytes(
        &self,
        bytes: &[u8],
        passphrase: &str,
    ) -> std::result::Result<VaultStatus, IpcError> {
        if bytes.is_empty() {
            return Err(IpcError::from(LiteAuthError::InvalidInput(
                "Backup payload is empty".into(),
            )));
        }
        let status = {
            let mut vault = self.lock_vault_mutex()?;
            vault
                .recover_vault_from_backup(bytes, passphrase)
                .map_err(IpcError::from)?
        };
        if status.unlocked {
            self.sync_prefs_from_settings(&status.settings);
        }
        self.touch_activity();
        Ok(status)
    }

    pub fn recover_vault_from_backup(
        &self,
        backup_base64: &str,
        passphrase: &str,
    ) -> std::result::Result<VaultStatus, IpcError> {
        let trimmed = backup_base64.trim();
        if trimmed.is_empty() || trimmed.len() > MAX_BACKUP_BASE64_LEN {
            return Err(IpcError::from(LiteAuthError::InvalidInput(
                "Backup payload is empty or exceeds size limit".into(),
            )));
        }
        let bytes = BASE64
            .decode(trimmed.as_bytes())
            .map_err(|_| IpcError::from(LiteAuthError::VaultCorrupted))?;
        self.recover_vault_from_backup_bytes(&bytes, passphrase)
    }

    pub fn copy_plain_text(&self, text: &str) -> std::result::Result<(), IpcError> {
        self.require_vault_unlocked()?;
        self.touch_activity();
        if text.len() > MAX_PLAIN_CLIPBOARD_BYTES {
            return Err(IpcError::from(LiteAuthError::InvalidInput(
                "Clipboard text exceeds maximum size limit".into(),
            )));
        }
        self.clipboard.copy_plain_text(text).map_err(IpcError::from)
    }

    pub fn read_clipboard_text(&self) -> std::result::Result<Option<String>, IpcError> {
        self.require_vault_unlocked()?;
        self.touch_activity();
        self.clipboard.read_text().map_err(IpcError::from)
    }

    pub fn update_account(
        &self,
        input: UpdateAccountInput,
    ) -> std::result::Result<AccountOtpView, IpcError> {
        self.check_and_enforce_idle_lock();
        self.touch_activity();
        let mut vault = self.lock_vault_mutex()?;
        vault
            .update_account(input, current_unix_ms())
            .map_err(IpcError::from)
    }

    pub fn delete_account(&self, id: &str) -> std::result::Result<(), IpcError> {
        self.check_and_enforce_idle_lock();
        self.touch_activity();
        let mut vault = self.lock_vault_mutex()?;
        vault.delete_account(id).map_err(IpcError::from)
    }

    pub fn reorder_accounts(&self, ordered_ids: Vec<String>) -> std::result::Result<(), IpcError> {
        self.check_and_enforce_idle_lock();
        self.touch_activity();
        let mut vault = self.lock_vault_mutex()?;
        vault.reorder_accounts(&ordered_ids).map_err(IpcError::from)
    }

    pub fn increment_hotp(&self, id: &str) -> std::result::Result<AccountOtpView, IpcError> {
        self.check_and_enforce_idle_lock();
        self.touch_activity();
        let mut vault = self.lock_vault_mutex()?;
        vault
            .increment_hotp(id, current_unix_ms())
            .map_err(IpcError::from)
    }

    pub fn copy_account_otp(&self, id: &str) -> std::result::Result<CopyOtpResult, IpcError> {
        self.check_and_enforce_idle_lock();
        self.touch_activity();
        let now_ms = current_unix_ms();
        let (code, clear_after_seconds) = {
            let vault = self.lock_vault_mutex()?;
            let status = vault.status();
            let code = Zeroizing::new(
                vault
                    .get_current_otp_code(id, now_ms)
                    .map_err(IpcError::from)?,
            );
            (code, status.settings.clipboard_clear_seconds)
        };
        self.clipboard
            .copy_sensitive(&code, clear_after_seconds)
            .map_err(IpcError::from)?;
        // Record last_used_at after clipboard copy succeeds so copying stays responsive.
        if let Ok(mut vault) = self.vault.lock() {
            let _ = vault.record_account_used(id, now_ms);
        }
        Ok(CopyOtpResult {
            copied: true,
            clear_after_seconds,
        })
    }

    pub fn reveal_account_secret(
        &self,
        id: &str,
        master_password: Option<String>,
    ) -> std::result::Result<RevealedAccountSecret, IpcError> {
        self.check_and_enforce_idle_lock();
        self.touch_activity();
        let password = master_password.map(Zeroizing::new);
        let vault = self.lock_vault_mutex()?;
        vault
            .reveal_account_secret(id, password.as_deref().map(String::as_str))
            .map_err(IpcError::from)
    }

    pub fn parse_uri(
        &self,
        raw_uri: &str,
    ) -> std::result::Result<Vec<ParsedAccountPreview>, IpcError> {
        self.require_vault_unlocked()?;
        let trimmed = raw_uri.trim();
        let lower = trimmed.to_ascii_lowercase();
        let parsed = if lower.starts_with("otpauth-migration://") {
            parse_migration_uri(trimmed).map_err(IpcError::from)?
        } else {
            vec![parse_otpauth_uri(trimmed).map_err(IpcError::from)?]
        };
        Ok(parsed.into_iter().map(ParsedAccountPreview::from).collect())
    }

    pub fn parse_uri_detailed(
        &self,
        raw_uri: &str,
    ) -> std::result::Result<ParseUriReport, IpcError> {
        self.require_vault_unlocked()?;
        let trimmed = raw_uri.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("otpauth-migration://") {
            let report = parse_migration_uri_detailed(trimmed).map_err(IpcError::from)?;
            Ok(ParseUriReport {
                accounts: report
                    .accounts
                    .into_iter()
                    .map(ParsedAccountPreview::from)
                    .collect(),
                skipped_invalid: report.skipped_invalid,
            })
        } else {
            let single = parse_otpauth_uri(trimmed).map_err(IpcError::from)?;
            Ok(ParseUriReport {
                accounts: vec![ParsedAccountPreview::from(single)],
                skipped_invalid: Vec::new(),
            })
        }
    }

    pub fn decode_qr_image_bytes(
        &self,
        bytes: &[u8],
    ) -> std::result::Result<Vec<ParsedAccountPreview>, IpcError> {
        self.require_vault_unlocked()?;
        let payloads = Zeroizing::new(decode_qr_from_image_bytes(bytes).map_err(IpcError::from)?);
        let parsed = parse_qr_payloads_to_accounts(&payloads).map_err(IpcError::from)?;
        self.require_vault_unlocked()?;
        Ok(parsed.into_iter().map(ParsedAccountPreview::from).collect())
    }

    pub fn decode_qr_image_base64(
        &self,
        image_base64: &str,
    ) -> std::result::Result<Vec<ParsedAccountPreview>, IpcError> {
        self.require_vault_unlocked()?;
        let clean = strip_data_url_prefix(image_base64);
        if clean.is_empty() || clean.len() > MAX_QR_BASE64_LEN {
            return Err(IpcError::from(LiteAuthError::QrDecodeFailed(
                "Encoded image is empty or exceeds size limit".into(),
            )));
        }
        let bytes = Zeroizing::new(BASE64.decode(clean.as_bytes()).map_err(|_| {
            IpcError::from(LiteAuthError::QrDecodeFailed("Invalid Base64 image".into()))
        })?);
        self.decode_qr_image_bytes(&bytes)
    }

    pub fn decode_qr_from_clipboard(
        &self,
    ) -> std::result::Result<Vec<ParsedAccountPreview>, IpcError> {
        self.require_vault_unlocked()?;
        let (width, height, rgba) = self
            .clipboard
            .read_image_rgba()
            .map_err(IpcError::from)?
            .ok_or_else(|| IpcError::from(LiteAuthError::ClipboardImportEmpty))?;
        let mut rgba = Zeroizing::new(rgba);
        let payloads = Zeroizing::new(
            decode_qr_from_rgba(width, height, std::mem::take(&mut *rgba))
                .map_err(IpcError::from)?,
        );
        let parsed = parse_qr_payloads_to_accounts(&payloads).map_err(IpcError::from)?;
        self.require_vault_unlocked()?;
        Ok(parsed.into_iter().map(ParsedAccountPreview::from).collect())
    }

    /// Recognizes an authenticator link or QR image from the system clipboard.
    pub fn recognize_clipboard_import(
        &self,
    ) -> std::result::Result<Vec<ParsedAccountPreview>, IpcError> {
        self.require_vault_unlocked()?;
        let text = self
            .clipboard
            .read_text()
            .map(|text| text.map(Zeroizing::new));
        match text {
            Ok(Some(text)) => {
                if let Some(result) = self.recognize_clipboard_text(&text)? {
                    return Ok(result);
                }
            }
            Ok(None) => {}
            Err(_) => {}
        }
        match self.clipboard.read_image_rgba() {
            Ok(Some((width, height, rgba))) => {
                let mut rgba = Zeroizing::new(rgba);
                let payloads = Zeroizing::new(
                    decode_qr_from_rgba(width, height, std::mem::take(&mut *rgba))
                        .map_err(IpcError::from)?,
                );
                let parsed = parse_qr_payloads_to_accounts(&payloads).map_err(IpcError::from)?;
                self.require_vault_unlocked()?;
                Ok(parsed.into_iter().map(ParsedAccountPreview::from).collect())
            }
            Ok(None) => Err(LiteAuthError::ClipboardImportEmpty.into()),
            Err(err) => Err(err.into()),
        }
    }

    pub fn recognize_clipboard_text(
        &self,
        text: &str,
    ) -> std::result::Result<Option<Vec<ParsedAccountPreview>>, IpcError> {
        self.require_vault_unlocked()?;
        if text.len() > MAX_PLAIN_CLIPBOARD_BYTES {
            return Err(LiteAuthError::InvalidInput(
                "Clipboard text exceeds maximum size limit".into(),
            )
            .into());
        }
        let text = text.trim().trim_start_matches('﻿').trim();
        let scheme = text.split_once("://").map(|(scheme, _)| scheme);
        if scheme.is_some_and(|s| {
            s.eq_ignore_ascii_case("otpauth") || s.eq_ignore_ascii_case("otpauth-migration")
        }) {
            let parsed = self.parse_uri(text)?;
            self.require_vault_unlocked()?;
            Ok(Some(parsed))
        } else {
            Ok(None)
        }
    }

    pub fn begin_screen_snip(&self) -> std::result::Result<ScreenCapturePreview, IpcError> {
        self.require_vault_unlocked()?;
        let (preview, png_bytes) = capture_virtual_screen_png().map_err(IpcError::from)?;
        let mut guard = self.pending_snip_png.lock().map_err(|_| {
            IpcError::from(LiteAuthError::SystemError("Snip state poisoned".into()))
        })?;
        *guard = Some(Zeroizing::new(png_bytes));
        Ok(preview)
    }

    /// Captures the virtual screen and returns `(width, height, raw_png_bytes)` for native GPUI preview.
    pub fn begin_screen_snip_png(
        &self,
    ) -> std::result::Result<(u32, u32, Zeroizing<Vec<u8>>), IpcError> {
        self.require_vault_unlocked()?;
        let (width, height, png_bytes) =
            capture_virtual_screen_raw_png().map_err(IpcError::from)?;
        let raw_copy = Zeroizing::new((*png_bytes).clone());
        let mut guard = self.pending_snip_png.lock().map_err(|_| {
            IpcError::from(LiteAuthError::SystemError("Snip state poisoned".into()))
        })?;
        *guard = Some(png_bytes);
        Ok((width, height, raw_copy))
    }

    pub fn finish_screen_snip(
        &self,
        region: ScreenRegion,
    ) -> std::result::Result<Vec<ParsedAccountPreview>, IpcError> {
        self.require_vault_unlocked()?;
        let png_bytes = {
            let mut guard = self.pending_snip_png.lock().map_err(|_| {
                IpcError::from(LiteAuthError::SystemError("Snip state poisoned".into()))
            })?;
            guard.take().ok_or_else(|| {
                IpcError::from(LiteAuthError::QrDecodeFailed(
                    "No active screen capture session".into(),
                ))
            })?
        };
        let payloads = decode_qr_from_cropped_png(&png_bytes, &region).map_err(IpcError::from)?;
        let parsed = parse_qr_payloads_to_accounts(&payloads).map_err(IpcError::from)?;
        Ok(parsed.into_iter().map(ParsedAccountPreview::from).collect())
    }

    pub fn cancel_screen_snip(&self) -> std::result::Result<(), IpcError> {
        let mut guard = self.pending_snip_png.lock().map_err(|_| {
            IpcError::from(LiteAuthError::SystemError("Snip state poisoned".into()))
        })?;
        *guard = None;
        Ok(())
    }

    pub fn set_master_password(
        &self,
        current_password: Option<String>,
        new_password: String,
    ) -> std::result::Result<VaultStatus, IpcError> {
        self.check_and_enforce_idle_lock();
        self.touch_activity();
        let current_password = current_password.map(Zeroizing::new);
        let new_password = Zeroizing::new(new_password);
        let mut vault = self.lock_vault_mutex()?;
        vault
            .set_master_password(
                current_password.as_deref().map(String::as_str),
                &new_password,
            )
            .map_err(IpcError::from)
    }

    pub fn remove_master_password(
        &self,
        current_password: String,
    ) -> std::result::Result<VaultStatus, IpcError> {
        self.check_and_enforce_idle_lock();
        self.touch_activity();
        let current_password = Zeroizing::new(current_password);
        let mut vault = self.lock_vault_mutex()?;
        vault
            .remove_master_password(&current_password)
            .map_err(IpcError::from)
    }

    pub fn update_settings(
        &self,
        settings: VaultSettings,
    ) -> std::result::Result<VaultSettings, IpcError> {
        self.check_and_enforce_idle_lock();
        self.touch_activity();
        let saved = {
            let mut vault = self.lock_vault_mutex()?;
            vault.update_settings(settings).map_err(IpcError::from)?
        };
        self.sync_prefs_from_settings(&saved);
        Ok(saved)
    }

    pub fn export_backup_bytes(&self, passphrase: &str) -> std::result::Result<Vec<u8>, IpcError> {
        self.check_and_enforce_idle_lock();
        self.touch_activity();
        let vault = self.lock_vault_mutex()?;
        vault.export_backup(passphrase).map_err(IpcError::from)
    }

    pub fn export_backup_base64(&self, passphrase: &str) -> std::result::Result<String, IpcError> {
        let bytes = self.export_backup_bytes(passphrase)?;
        Ok(BASE64.encode(&bytes))
    }

    pub fn import_backup_bytes(
        &self,
        bytes: &[u8],
        passphrase: &str,
        replace_existing: bool,
    ) -> std::result::Result<usize, IpcError> {
        self.require_vault_unlocked()?;
        if bytes.is_empty() {
            return Err(IpcError::from(LiteAuthError::InvalidInput(
                "Backup payload is empty".into(),
            )));
        }
        let mut vault = self.lock_vault_mutex()?;
        vault
            .import_backup(bytes, passphrase, replace_existing)
            .map_err(IpcError::from)
    }

    pub fn import_backup_base64(
        &self,
        backup_base64: &str,
        passphrase: &str,
        replace_existing: bool,
    ) -> std::result::Result<usize, IpcError> {
        self.require_vault_unlocked()?;
        let trimmed = backup_base64.trim();
        if trimmed.is_empty() || trimmed.len() > MAX_BACKUP_BASE64_LEN {
            return Err(IpcError::from(LiteAuthError::InvalidInput(
                "Backup payload is empty or exceeds size limit".into(),
            )));
        }
        let bytes = BASE64
            .decode(trimmed.as_bytes())
            .map_err(|_| IpcError::from(LiteAuthError::VaultCorrupted))?;
        self.import_backup_bytes(&bytes, passphrase, replace_existing)
    }

    pub fn get_system_clock(&self) -> SystemClockInfo {
        SystemClockInfo {
            unix_ms: current_unix_ms(),
        }
    }

    fn require_vault_unlocked(&self) -> std::result::Result<(), IpcError> {
        self.check_and_enforce_idle_lock();
        let vault = self.lock_vault_mutex()?;
        if !vault.is_unlocked() {
            return Err(IpcError::from(LiteAuthError::VaultLocked));
        }
        Ok(())
    }

    fn lock_vault_mutex(
        &self,
    ) -> std::result::Result<std::sync::MutexGuard<'_, VaultService>, IpcError> {
        self.vault
            .lock()
            .map_err(|_| IpcError::from(LiteAuthError::SystemError("Vault state poisoned".into())))
    }
}

fn strip_data_url_prefix(input: &str) -> &str {
    let trimmed = input.trim();
    if let Some((_, b64)) = trimmed.split_once(";base64,") {
        b64.trim()
    } else {
        trimmed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::otp::{OtpAlgorithm, OtpType};
    use crate::system::clipboard::InMemoryClipboardBackend;
    use crate::vault::crypto::export_encrypted_backup;
    use image::{DynamicImage, ImageFormat, Luma};
    use qrcode::QrCode;

    fn render_test_qr_png(content: &str) -> Vec<u8> {
        let code = QrCode::new(content.as_bytes()).unwrap();
        let image = code.render::<Luma<u8>>().min_dimensions(240, 240).build();
        let mut cursor = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageLuma8(image)
            .write_to(&mut cursor, ImageFormat::Png)
            .unwrap();
        cursor.into_inner()
    }

    #[test]
    fn command_flow_add_copy_lock_and_qr_clipboard_decode() {
        let dir = tempfile::tempdir().unwrap();
        let cb = Arc::new(InMemoryClipboardBackend::default());
        let state = AppState::new_with_deps(
            VaultStorage::new(dir.path().join("vault.dat")),
            default_key_protector(),
            KdfParams::fast_for_test(),
            cb.clone(),
        )
        .unwrap();

        let status = state.get_vault_status().unwrap();
        assert!(status.unlocked);

        let added = state
            .add_account(AddAccountInput {
                issuer: "GitHub".into(),
                name: "alice@example.com".into(),
                note: "".into(),
                secret: "JBSWY3DPEHPK3PXP".into(),
                otp_type: OtpType::Totp,
                algorithm: OtpAlgorithm::Sha1,
                digits: 6,
                period: 30,
                counter: 0,
            })
            .unwrap();
        assert_eq!(added.code.len(), 6);

        // Copy OTP places unspaced digits on clipboard
        let copied = state.copy_account_otp(&added.id).unwrap();
        assert!(copied.copied);
        let clip_text = cb.get_text().unwrap().unwrap();
        assert_eq!(clip_text.len(), 6);
        assert!(!clip_text.contains(' '));

        // Parse otpauth URI while unlocked
        let parsed = state
            .parse_uri(
                "otpauth://totp/Google:work%40corp.com?secret=JBSWY3DPEHPK3PXP&issuer=Google",
            )
            .unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].issuer, "Google");
        assert_eq!(parsed[0].name, "work@corp.com");

        // Locking clears sensitive clipboard and blocks all reads/QR/snip/import operations
        let locked = state.lock_vault().unwrap();
        assert!(!locked.unlocked);
        assert_eq!(cb.get_text().unwrap(), None);
        assert!(state.list_accounts().is_err());
        assert!(state.decode_qr_from_clipboard().is_err());
        assert!(state.begin_screen_snip().is_err());
        assert!(state
            .import_backup_base64("AAAA", "pass1234", false)
            .is_err());
    }

    #[test]
    fn clipboard_recognition_imports_uri_text_and_rejects_oversized_text() {
        let dir = tempfile::tempdir().unwrap();
        let cb = Arc::new(InMemoryClipboardBackend::default());
        let state = AppState::new_with_deps(
            VaultStorage::new(dir.path().join("vault.dat")),
            default_key_protector(),
            KdfParams::fast_for_test(),
            cb.clone(),
        )
        .unwrap();

        cb.set_text(
            "\u{feff}  otpauth://totp/GitHub:alice?secret=JBSWY3DPEHPK3PXP&issuer=GitHub  ",
        )
        .unwrap();
        let imported = state.recognize_clipboard_import().unwrap();
        assert_eq!(imported.len(), 1);
        assert_eq!(imported[0].issuer, "GitHub");
        assert_eq!(imported[0].name, "alice");

        cb.set_text(&"x".repeat(MAX_PLAIN_CLIPBOARD_BYTES + 1))
            .unwrap();
        assert_eq!(
            state.recognize_clipboard_import().unwrap_err().code,
            crate::error::ErrorCode::InvalidInput
        );
    }

    #[test]
    fn clipboard_recognition_decodes_qr_image_and_reports_empty_clipboard() {
        let dir = tempfile::tempdir().unwrap();
        let cb = Arc::new(InMemoryClipboardBackend::default());
        let state = AppState::new_with_deps(
            VaultStorage::new(dir.path().join("vault.dat")),
            default_key_protector(),
            KdfParams::fast_for_test(),
            cb.clone(),
        )
        .unwrap();

        assert_eq!(
            state.recognize_clipboard_import().unwrap_err().code,
            crate::error::ErrorCode::ClipboardImportEmpty
        );

        let uri = "otpauth://totp/GitHub:alice?secret=JBSWY3DPEHPK3PXP&issuer=GitHub";
        let image = image::load_from_memory(&render_test_qr_png(uri))
            .unwrap()
            .into_rgba8();
        let (width, height) = image.dimensions();
        cb.set_mock_image(width, height, image.into_raw());
        let imported = state.recognize_clipboard_import().unwrap();
        assert_eq!(imported.len(), 1);
        assert_eq!(imported[0].name, "alice");
    }

    #[test]
    fn crafted_backup_with_invalid_account_is_rejected_and_cannot_brick_vault() {
        let dir = tempfile::tempdir().unwrap();
        let cb = Arc::new(InMemoryClipboardBackend::default());
        let state = AppState::new_with_deps(
            VaultStorage::new(dir.path().join("vault.dat")),
            default_key_protector(),
            KdfParams::fast_for_test(),
            cb,
        )
        .unwrap();

        // Crafted backup payload containing invalid digits=7 and invalid Base32 secret
        let bad_payload = br#"{"schema_version":1,"accounts":[{"id":"1","issuer":"Bad","name":"user","note":"","secret":"NOT!VALID","otp_type":"totp","algorithm":"SHA1","digits":7,"period":0,"counter":0,"pinned":false,"order":0,"created_at":1,"updated_at":1}]}"#;
        let encrypted =
            export_encrypted_backup(bad_payload, "backup-pass-123", KdfParams::fast_for_test())
                .unwrap();
        let b64 = BASE64.encode(&encrypted);

        assert!(state
            .import_backup_base64(&b64, "backup-pass-123", true)
            .is_err());
        // Vault remains completely healthy and listable
        assert!(state.list_accounts().unwrap().is_empty());
    }

    #[test]
    fn quick_accounts_sort_recent_and_prefs_survive_lock_in_portable_mode() {
        let dir = tempfile::tempdir().unwrap();
        let cb = Arc::new(InMemoryClipboardBackend::default());
        let state = AppState::new_with_full_deps(
            VaultStorage::new(dir.path().join("vault.dat")),
            PrefsStore::new(dir.path().join("prefs.json")),
            true,
            default_key_protector(),
            KdfParams::fast_for_test(),
            cb,
        )
        .unwrap();

        let status = state.get_vault_status().unwrap();
        assert!(status.portable_mode);

        let a1 = state
            .add_account(AddAccountInput {
                issuer: "GitHub".into(),
                name: "one".into(),
                note: "".into(),
                secret: "JBSWY3DPEHPK3PXP".into(),
                otp_type: OtpType::Totp,
                algorithm: OtpAlgorithm::Sha1,
                digits: 6,
                period: 30,
                counter: 0,
            })
            .unwrap();
        let a2 = state
            .add_account(AddAccountInput {
                issuer: "AWS".into(),
                name: "two".into(),
                note: "".into(),
                secret: "KRSXG5CTMVRXEZLU".into(),
                otp_type: OtpType::Totp,
                algorithm: OtpAlgorithm::Sha1,
                digits: 6,
                period: 30,
                counter: 0,
            })
            .unwrap();

        // Duplicate account rejected through AppState boundary
        let dup_err = state
            .add_account(AddAccountInput {
                issuer: "GitHub Dup".into(),
                name: "dup".into(),
                note: "".into(),
                secret: "jbsw-y3dp-ehpk-3pxp".into(),
                otp_type: OtpType::Totp,
                algorithm: OtpAlgorithm::Sha1,
                digits: 6,
                period: 30,
                counter: 0,
            })
            .unwrap_err();
        assert_eq!(dup_err.code, crate::error::ErrorCode::DuplicateAccount);

        // Enable popup_sort_recent + dark theme, then copy a2
        let mut settings = status.settings;
        settings.popup_sort_recent = true;
        settings.theme = crate::vault::model::ThemeMode::Dark;
        state.update_settings(settings).unwrap();

        state.copy_account_otp(&a2.id).unwrap();
        let quick = state.list_quick_accounts().unwrap();
        assert_eq!(quick[0].id, a2.id);
        assert!(quick[0].last_used_at > 0);
        assert_eq!(quick[1].id, a1.id);

        // Lock vault -> locked status still retains dark theme & popup_sort_recent from prefs.json
        state
            .set_master_password(None, "strong-pass-123".to_string())
            .unwrap();
        let locked = state.lock_vault().unwrap();
        assert!(!locked.unlocked);
        assert!(locked.portable_mode);
        assert_eq!(locked.settings.theme, crate::vault::model::ThemeMode::Dark);
        assert!(locked.settings.popup_sort_recent);
    }

    #[test]
    fn plain_clipboard_and_corrupted_recovery_and_batch_detailed_ipc() {
        let dir = tempfile::tempdir().unwrap();
        let cb = Arc::new(InMemoryClipboardBackend::default());
        let state = AppState::new_with_deps(
            VaultStorage::new(dir.path().join("vault.dat")),
            default_key_protector(),
            KdfParams::fast_for_test(),
            cb,
        )
        .unwrap();

        // Plain clipboard read/write works when unlocked
        state.copy_plain_text("decoded-base64-text").unwrap();
        assert_eq!(
            state.read_clipboard_text().unwrap().as_deref(),
            Some("decoded-base64-text")
        );

        // Batch detailed import skips invalid entries and reports index + issuer/name
        let report = state
            .add_accounts_batch_detailed(
                vec![
                    AddAccountInput {
                        issuer: "GitHub".into(),
                        name: "good".into(),
                        note: String::new(),
                        secret: "JBSWY3DPEHPK3PXP".into(),
                        otp_type: OtpType::Totp,
                        algorithm: OtpAlgorithm::Sha1,
                        digits: 6,
                        period: 30,
                        counter: 0,
                    },
                    AddAccountInput {
                        issuer: "BadCo".into(),
                        name: "bad".into(),
                        note: String::new(),
                        secret: "BAD!SECRET".into(),
                        otp_type: OtpType::Totp,
                        algorithm: OtpAlgorithm::Sha1,
                        digits: 6,
                        period: 30,
                        counter: 0,
                    },
                ],
                true,
            )
            .unwrap();
        assert_eq!(report.imported.len(), 1);
        assert_eq!(report.skipped_invalid.len(), 1);
        assert_eq!(report.skipped_invalid[0].index, 2);
        assert_eq!(report.skipped_invalid[0].issuer, "BadCo");

        let backup_b64 = state.export_backup_base64("recover-pass-42").unwrap();
        drop(state);

        // Corrupt both primary & backup -> AppState initializes into corrupted recovery state
        std::fs::write(dir.path().join("vault.dat"), b"broken1").unwrap();
        std::fs::write(dir.path().join("vault.dat.bak"), b"broken2").unwrap();
        let recovered_state = AppState::new_with_deps(
            VaultStorage::new(dir.path().join("vault.dat")),
            default_key_protector(),
            KdfParams::fast_for_test(),
            Arc::new(InMemoryClipboardBackend::default()),
        )
        .unwrap();
        let st = recovered_state.get_vault_status().unwrap();
        assert!(st.corrupted);
        assert!(!st.unlocked);

        let restored = recovered_state
            .recover_vault_from_backup(&backup_b64, "recover-pass-42")
            .unwrap();
        assert!(restored.unlocked);
        assert!(!restored.corrupted);
        assert_eq!(restored.account_count, 1);
    }
}
