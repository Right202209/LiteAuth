use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use zeroize::Zeroizing;

use crate::error::{LiteAuthError, Result};
use crate::otp::uri::{build_otpauth_uri, ParsedOtpAccount};
use crate::otp::{
    canonicalize_base32_secret, decode_base32_secret, generate_hotp, generate_totp,
    normalize_base32_secret, validate_otp_params, OtpType,
};
use crate::qr::generate_qr_svg;
use crate::vault::crypto::{
    decrypt_vault_dpapi, decrypt_vault_with_password, encrypt_vault_dpapi,
    encrypt_vault_with_derived_key, encrypt_vault_with_password, export_encrypted_backup,
    generate_random_key, import_encrypted_backup, KdfParams, KeyProtector, ENVELOPE_MAGIC, KEY_LEN,
};
use crate::vault::model::{
    AccountOtpView, AccountRecord, AddAccountInput, AuthMode, RevealedAccountSecret,
    UpdateAccountInput, VaultData, VaultSettings, VaultStatus, CURRENT_SCHEMA_VERSION,
};
use crate::vault::storage::{parse_and_migrate_vault, serialize_vault_data, VaultStorage};

const MAX_TEXT_FIELD_LEN: usize = 200;
const MAX_NOTE_LEN: usize = 1_000;
const MIN_MASTER_PASSWORD_LEN: usize = 6;
const MAX_BACKUP_BYTES: usize = 10 * 1024 * 1024;
const MAX_IMPORT_ACCOUNTS: usize = 1_000;

enum ActiveKey {
    Dpapi {
        dek: Zeroizing<[u8; KEY_LEN]>,
    },
    MasterPassword {
        key: Zeroizing<[u8; KEY_LEN]>,
        salt: Vec<u8>,
        kdf: KdfParams,
    },
}

impl ActiveKey {
    fn auth_mode(&self) -> AuthMode {
        match self {
            Self::Dpapi { .. } => AuthMode::Dpapi,
            Self::MasterPassword { .. } => AuthMode::MasterPassword,
        }
    }
}

struct UnlockedVault {
    data: VaultData,
    key: ActiveKey,
}

/// Core stateful Vault service enforcing lock boundaries, Zeroize-on-lock,
/// strict input validation, and atomic encrypted persistence.
pub struct VaultService {
    storage: VaultStorage,
    protector: Box<dyn KeyProtector>,
    kdf_params: KdfParams,
    unlocked: Option<UnlockedVault>,
    cached_auth_mode: AuthMode,
    initialized: bool,
    portable_mode: bool,
}

impl VaultService {
    pub fn new(
        storage: VaultStorage,
        protector: Box<dyn KeyProtector>,
        kdf_params: KdfParams,
    ) -> Result<Self> {
        Self::new_with_portable_mode(storage, protector, kdf_params, false)
    }

    pub fn new_with_portable_mode(
        storage: VaultStorage,
        protector: Box<dyn KeyProtector>,
        kdf_params: KdfParams,
        portable_mode: bool,
    ) -> Result<Self> {
        let mut service = Self {
            storage,
            protector,
            kdf_params,
            unlocked: None,
            cached_auth_mode: AuthMode::Dpapi,
            initialized: false,
            portable_mode,
        };
        service.bootstrap()?;
        Ok(service)
    }

    pub fn is_portable_mode(&self) -> bool {
        self.portable_mode
    }

    fn bootstrap(&mut self) -> Result<()> {
        let Some(envelope) = self.storage.load_envelope()? else {
            // Fresh installation: initialize an empty DPAPI-protected vault automatically.
            let dek = generate_random_key();
            let data = VaultData::default();
            let plaintext = serialize_vault_data(&data)?;
            let envelope = encrypt_vault_dpapi(&plaintext, &dek, self.protector.as_ref())?;
            self.storage.save_envelope(&envelope)?;
            self.unlocked = Some(UnlockedVault {
                data,
                key: ActiveKey::Dpapi { dek },
            });
            self.cached_auth_mode = AuthMode::Dpapi;
            self.initialized = true;
            return Ok(());
        };

        self.initialized = true;
        self.cached_auth_mode = envelope.auth_mode;

        if envelope.auth_mode == AuthMode::Dpapi {
            self.unlock_dpapi()?;
        }
        Ok(())
    }

    pub fn status(&self) -> VaultStatus {
        match &self.unlocked {
            Some(state) => VaultStatus {
                initialized: self.initialized,
                unlocked: true,
                auth_mode: state.key.auth_mode(),
                account_count: state.data.accounts.len(),
                portable_mode: self.portable_mode,
                settings: state.data.settings.clone(),
            },
            None => VaultStatus {
                initialized: self.initialized,
                unlocked: false,
                auth_mode: self.cached_auth_mode,
                account_count: 0,
                portable_mode: self.portable_mode,
                settings: VaultSettings::default(),
            },
        }
    }

    pub fn is_unlocked(&self) -> bool {
        self.unlocked.is_some()
    }

    pub fn auth_mode(&self) -> AuthMode {
        self.unlocked
            .as_ref()
            .map(|u| u.key.auth_mode())
            .unwrap_or(self.cached_auth_mode)
    }

    /// Unlocks a DPAPI-mode vault (no password required).
    pub fn unlock_dpapi(&mut self) -> Result<VaultStatus> {
        let candidates = self.storage.load_envelope_candidates()?;
        if candidates.is_empty() {
            return Err(LiteAuthError::VaultCorrupted);
        }

        let mut last_err = LiteAuthError::VaultCorrupted;
        for (env, from_backup) in candidates {
            if env.auth_mode != AuthMode::Dpapi {
                self.cached_auth_mode = AuthMode::MasterPassword;
                return Err(LiteAuthError::VaultLocked);
            }
            match decrypt_vault_dpapi(&env, self.protector.as_ref()) {
                Ok(material) => {
                    let data = parse_and_migrate_vault(&material.plaintext)?;
                    if from_backup {
                        let _ = self.storage.heal_primary_from_verified_envelope(&env);
                    }
                    self.cached_auth_mode = AuthMode::Dpapi;
                    self.unlocked = Some(UnlockedVault {
                        data,
                        key: ActiveKey::Dpapi { dek: material.key },
                    });
                    return Ok(self.status());
                }
                Err(e) => last_err = e,
            }
        }

        Err(last_err)
    }

    /// Unlocks a MasterPassword-mode vault.
    /// Rolls back to `.bak` ONLY if the primary file is missing or structurally unreadable —
    /// NEVER downgrades from MasterPassword to DPAPI and never masks `WrongPassword`.
    pub fn unlock_with_password(&mut self, password: &str) -> Result<VaultStatus> {
        let (env, from_backup) = self
            .storage
            .load_envelope_with_source()?
            .ok_or(LiteAuthError::VaultCorrupted)?;

        if env.auth_mode != AuthMode::MasterPassword {
            if self.cached_auth_mode == AuthMode::MasterPassword {
                return Err(LiteAuthError::VaultCorrupted);
            }
            return self.unlock_dpapi();
        }

        let material = decrypt_vault_with_password(&env, password, ENVELOPE_MAGIC)?;
        let data = parse_and_migrate_vault(&material.plaintext)?;
        let salt = material.salt.ok_or(LiteAuthError::VaultCorrupted)?;
        let kdf = material.kdf.ok_or(LiteAuthError::VaultCorrupted)?;
        if from_backup {
            let _ = self.storage.heal_primary_from_verified_envelope(&env);
        }
        self.cached_auth_mode = AuthMode::MasterPassword;
        self.unlocked = Some(UnlockedVault {
            data,
            key: ActiveKey::MasterPassword {
                key: material.key,
                salt,
                kdf,
            },
        });
        Ok(self.status())
    }

    /// Locks the vault immediately, dropping and zeroizing all decrypted secrets and keys in memory.
    pub fn lock(&mut self) -> VaultStatus {
        if let Some(state) = self.unlocked.take() {
            self.cached_auth_mode = state.key.auth_mode();
            // `state` (VaultData + ActiveKey) drops here and runs `ZeroizeOnDrop` on all keys & secrets.
        }
        self.status()
    }

    /// Lists all accounts sorted by pinned-first then `order`, with live OTP codes calculated at `now_ms`.
    pub fn list_accounts(&self, now_ms: u64) -> Result<Vec<AccountOtpView>> {
        self.list_accounts_sorted(now_ms, false)
    }

    /// Lists all accounts with live OTP codes. When `sort_recent` is true, sorts by `last_used_at`
    /// descending (falling back to pinned-first then manual `order`).
    pub fn list_accounts_sorted(
        &self,
        now_ms: u64,
        sort_recent: bool,
    ) -> Result<Vec<AccountOtpView>> {
        let state = self.require_unlocked()?;
        let mut records: Vec<&AccountRecord> = state.data.accounts.iter().collect();
        records.sort_by(|a, b| {
            if sort_recent {
                b.last_used_at
                    .cmp(&a.last_used_at)
                    .then_with(|| b.pinned.cmp(&a.pinned))
                    .then_with(|| a.order.cmp(&b.order))
                    .then_with(|| a.created_at.cmp(&b.created_at))
            } else {
                b.pinned
                    .cmp(&a.pinned)
                    .then_with(|| a.order.cmp(&b.order))
                    .then_with(|| a.created_at.cmp(&b.created_at))
            }
        });

        let mut views = Vec::with_capacity(records.len());
        for rec in records {
            views.push(build_otp_view(rec, now_ms)?);
        }
        Ok(views)
    }

    /// Records `last_used_at` when an account's OTP code is copied and persists atomically.
    /// Skips redundant disk writes if `last_used_at` already matches `now_ms / 1000`.
    pub fn record_account_used(&mut self, id: &str, now_ms: u64) -> Result<()> {
        let now_sec = now_ms / 1_000;
        {
            let state = self.require_unlocked()?;
            let rec = state
                .data
                .accounts
                .iter()
                .find(|a| a.id == id)
                .ok_or(LiteAuthError::AccountNotFound)?;
            if rec.last_used_at == now_sec {
                return Ok(());
            }
        }
        let mut next_data = self.require_unlocked()?.data.clone();
        let rec = next_data
            .accounts
            .iter_mut()
            .find(|a| a.id == id)
            .ok_or(LiteAuthError::AccountNotFound)?;
        rec.last_used_at = now_sec;
        self.persist_data(&next_data)?;
        self.require_unlocked_mut()?.data = next_data;
        Ok(())
    }

    /// Returns the raw current OTP code for a single account (for secure clipboard copy).
    pub fn get_current_otp_code(&self, id: &str, now_ms: u64) -> Result<String> {
        let state = self.require_unlocked()?;
        let rec = state
            .data
            .accounts
            .iter()
            .find(|a| a.id == id)
            .ok_or(LiteAuthError::AccountNotFound)?;
        let view = build_otp_view(rec, now_ms)?;
        Ok(view.code)
    }

    /// Adds a single validated 2FA account and persists atomically.
    /// Rejects duplicates where both decoded secret bytes and `otp_type` match an existing account.
    pub fn add_account(&mut self, input: AddAccountInput, now_ms: u64) -> Result<AccountOtpView> {
        let created = self.add_accounts_batch(vec![input], now_ms)?;
        created
            .into_iter()
            .next()
            .ok_or(LiteAuthError::DuplicateAccount)
    }

    /// Adds multiple validated accounts in a single transactional, atomic vault write.
    /// Deduplicates by `(decoded_raw_secret_bytes, otp_type)` against existing accounts and
    /// within the incoming batch; returns `DuplicateAccount` if every incoming entry already exists.
    pub fn add_accounts_batch(
        &mut self,
        inputs: Vec<AddAccountInput>,
        now_ms: u64,
    ) -> Result<Vec<AccountOtpView>> {
        if inputs.is_empty() {
            return Err(LiteAuthError::InvalidInput(
                "At least one account is required".into(),
            ));
        }

        let now_sec = now_ms / 1_000;
        let mut next_data = self.require_unlocked()?.data.clone();
        let mut seen_fingerprints = collect_secret_fingerprints(&next_data.accounts);

        let mut prepared = Vec::with_capacity(inputs.len());
        for input in inputs {
            let rec = validate_and_build_record(input, now_sec)?;
            let fp = account_secret_fingerprint(&rec.secret, rec.otp_type)?;
            if !seen_fingerprints.insert(fp) {
                continue;
            }
            prepared.push(rec);
        }

        if prepared.is_empty() {
            return Err(LiteAuthError::DuplicateAccount);
        }

        let start_order = next_data
            .accounts
            .iter()
            .map(|a| a.order)
            .max()
            .map_or(0, |m| m + 1);
        for (idx, rec) in prepared.iter_mut().enumerate() {
            rec.order = start_order + idx as i64;
        }
        next_data.accounts.extend(prepared.iter().cloned());

        self.persist_data(&next_data)?;
        self.require_unlocked_mut()?.data = next_data;

        let mut views = Vec::with_capacity(prepared.len());
        for rec in &prepared {
            views.push(build_otp_view(rec, now_ms)?);
        }
        Ok(views)
    }

    /// Updates ONLY metadata (issuer, name, note, pinned). Never alters secret, algorithm, digits, period, or counter.
    pub fn update_account(
        &mut self,
        patch: UpdateAccountInput,
        now_ms: u64,
    ) -> Result<AccountOtpView> {
        let issuer = sanitize_text(&patch.issuer, MAX_TEXT_FIELD_LEN, "Issuer")?;
        let name = sanitize_text(&patch.name, MAX_TEXT_FIELD_LEN, "Account name")?;
        let note = sanitize_text(&patch.note, MAX_NOTE_LEN, "Note")?;
        if issuer.is_empty() && name.is_empty() {
            return Err(LiteAuthError::InvalidInput(
                "Account name or issuer must not be empty".into(),
            ));
        }

        let mut next_data = self.require_unlocked()?.data.clone();
        let updated_rec = {
            let rec = next_data
                .accounts
                .iter_mut()
                .find(|a| a.id == patch.id)
                .ok_or(LiteAuthError::AccountNotFound)?;
            rec.issuer = issuer;
            rec.name = name;
            rec.note = note;
            rec.pinned = patch.pinned;
            rec.updated_at = now_ms / 1_000;
            rec.clone()
        };

        self.persist_data(&next_data)?;
        self.require_unlocked_mut()?.data = next_data;
        build_otp_view(&updated_rec, now_ms)
    }

    /// Deletes an account by ID transactionally and persists atomically.
    pub fn delete_account(&mut self, id: &str) -> Result<()> {
        let mut next_data = self.require_unlocked()?.data.clone();
        let prev_len = next_data.accounts.len();
        next_data.accounts.retain(|a| a.id != id);
        if next_data.accounts.len() == prev_len {
            return Err(LiteAuthError::AccountNotFound);
        }
        self.persist_data(&next_data)?;
        self.require_unlocked_mut()?.data = next_data;
        Ok(())
    }

    /// Persists a new manual card ordering across accounts transactionally.
    pub fn reorder_accounts(&mut self, ordered_ids: &[String]) -> Result<()> {
        let mut next_data = self.require_unlocked()?.data.clone();
        let order_map: HashMap<&str, i64> = ordered_ids
            .iter()
            .enumerate()
            .map(|(idx, id)| (id.as_str(), idx as i64))
            .collect();

        let mut fallback = ordered_ids.len() as i64;
        for rec in &mut next_data.accounts {
            if let Some(&pos) = order_map.get(rec.id.as_str()) {
                rec.order = pos;
            } else {
                rec.order = fallback;
                fallback += 1;
            }
        }
        self.persist_data(&next_data)?;
        self.require_unlocked_mut()?.data = next_data;
        Ok(())
    }

    /// Increments an HOTP account's counter transactionally and returns its newly computed view.
    pub fn increment_hotp(&mut self, id: &str, now_ms: u64) -> Result<AccountOtpView> {
        let mut next_data = self.require_unlocked()?.data.clone();
        let updated_rec = {
            let rec = next_data
                .accounts
                .iter_mut()
                .find(|a| a.id == id)
                .ok_or(LiteAuthError::AccountNotFound)?;
            if rec.otp_type != OtpType::Hotp {
                return Err(LiteAuthError::InvalidInput(
                    "Only HOTP accounts support counter increment".into(),
                ));
            }
            rec.counter = rec.counter.saturating_add(1);
            rec.updated_at = now_ms / 1_000;
            rec.clone()
        };

        self.persist_data(&next_data)?;
        self.require_unlocked_mut()?.data = next_data;
        build_otp_view(&updated_rec, now_ms)
    }

    /// Reveals an account's raw secret and single-account `otpauth://` QR SVG.
    /// If master password mode is active, re-verifies the master password first.
    pub fn reveal_account_secret(
        &self,
        id: &str,
        master_password: Option<&str>,
    ) -> Result<RevealedAccountSecret> {
        let state = self.require_unlocked()?;
        if let ActiveKey::MasterPassword { key, salt, kdf } = &state.key {
            let supplied = master_password.ok_or(LiteAuthError::WrongPassword)?;
            let derived = crate::vault::crypto::derive_key_argon2id(supplied, salt, *kdf)?;
            if !constant_time_eq(&*derived, &**key) {
                return Err(LiteAuthError::WrongPassword);
            }
        }

        let rec = state
            .data
            .accounts
            .iter()
            .find(|a| a.id == id)
            .ok_or(LiteAuthError::AccountNotFound)?;

        let parsed = ParsedOtpAccount {
            issuer: rec.issuer.clone(),
            name: rec.name.clone(),
            secret: Zeroizing::new(rec.secret.clone()),
            otp_type: rec.otp_type,
            algorithm: rec.algorithm,
            digits: rec.digits,
            period: rec.period,
            counter: rec.counter,
        };
        let uri = build_otpauth_uri(&parsed)?;
        let qr_svg = generate_qr_svg(&uri)?;

        Ok(RevealedAccountSecret {
            id: rec.id.clone(),
            secret: rec.secret.clone(),
            otpauth_uri: (*uri).clone(),
            qr_svg,
        })
    }

    /// Enables or changes the master password.
    pub fn set_master_password(
        &mut self,
        current_password: Option<&str>,
        new_password: &str,
    ) -> Result<VaultStatus> {
        if new_password.chars().count() < MIN_MASTER_PASSWORD_LEN {
            return Err(LiteAuthError::InvalidInput(format!(
                "Master password must be at least {MIN_MASTER_PASSWORD_LEN} characters"
            )));
        }

        self.verify_current_master_password_if_enabled(current_password)?;

        let plaintext = {
            let state = self.require_unlocked()?;
            serialize_vault_data(&state.data)?
        };
        let (envelope, key, salt) =
            encrypt_vault_with_password(&plaintext, new_password, self.kdf_params)?;
        self.storage.save_envelope_and_sync_backup(&envelope)?;

        if let Some(state) = self.unlocked.as_mut() {
            state.key = ActiveKey::MasterPassword {
                key,
                salt,
                kdf: self.kdf_params,
            };
        }
        self.cached_auth_mode = AuthMode::MasterPassword;
        Ok(self.status())
    }

    /// Disables master password mode and switches back to Windows DPAPI protection.
    pub fn remove_master_password(&mut self, current_password: &str) -> Result<VaultStatus> {
        self.verify_current_master_password_if_enabled(Some(current_password))?;

        let plaintext = {
            let state = self.require_unlocked()?;
            serialize_vault_data(&state.data)?
        };
        let dek = generate_random_key();
        let envelope = encrypt_vault_dpapi(&plaintext, &dek, self.protector.as_ref())?;
        self.storage.save_envelope_and_sync_backup(&envelope)?;

        if let Some(state) = self.unlocked.as_mut() {
            state.key = ActiveKey::Dpapi { dek };
        }
        self.cached_auth_mode = AuthMode::Dpapi;
        Ok(self.status())
    }

    pub fn update_settings(&mut self, settings: VaultSettings) -> Result<VaultSettings> {
        if settings.clipboard_clear_seconds > 600 {
            return Err(LiteAuthError::InvalidInput(
                "Clipboard auto-clear duration must be <= 600 seconds".into(),
            ));
        }
        if settings.auto_lock_minutes > 1_440 {
            return Err(LiteAuthError::InvalidInput(
                "Auto-lock timeout must be <= 1440 minutes".into(),
            ));
        }
        let mut next_data = self.require_unlocked()?.data.clone();
        next_data.settings = settings.clone();
        self.persist_data(&next_data)?;
        self.require_unlocked_mut()?.data = next_data;
        Ok(settings)
    }

    /// Exports an AES-256-GCM + Argon2id encrypted `.liteauth` backup blob.
    pub fn export_backup(&self, passphrase: &str) -> Result<Vec<u8>> {
        let state = self.require_unlocked()?;
        let plaintext = serialize_vault_data(&state.data)?;
        export_encrypted_backup(&plaintext, passphrase, self.kdf_params)
    }

    /// Imports accounts from an encrypted `.liteauth` backup blob.
    /// Requires the vault to be unlocked first, validates every imported account before mutating state,
    /// and when `replace_existing` is false merges avoiding duplicates.
    pub fn import_backup(
        &mut self,
        backup_bytes: &[u8],
        passphrase: &str,
        replace_existing: bool,
    ) -> Result<usize> {
        // Require unlocked vault BEFORE running Argon2id decryption
        let _ = self.require_unlocked()?;
        if backup_bytes.is_empty() || backup_bytes.len() > MAX_BACKUP_BYTES {
            return Err(LiteAuthError::InvalidInput(
                "Backup file is empty or exceeds size limit".into(),
            ));
        }

        let plaintext = import_encrypted_backup(backup_bytes, passphrase)?;
        let mut imported = parse_and_migrate_vault(&plaintext)?;
        let raw_accounts = std::mem::take(&mut imported.accounts);
        if raw_accounts.len() > MAX_IMPORT_ACCOUNTS {
            return Err(LiteAuthError::InvalidInput(
                "Backup contains too many accounts".into(),
            ));
        }

        // Validate and normalize every imported account so a crafted backup can never brick the vault
        let mut validated_accounts = Vec::with_capacity(raw_accounts.len());
        let mut seen_ids = HashSet::with_capacity(raw_accounts.len());
        for mut acc in raw_accounts {
            acc.issuer = sanitize_text(&acc.issuer, MAX_TEXT_FIELD_LEN, "Issuer")?;
            acc.name = sanitize_text(&acc.name, MAX_TEXT_FIELD_LEN, "Account name")?;
            acc.note = sanitize_text(&acc.note, MAX_NOTE_LEN, "Note")?;
            if acc.issuer.is_empty() && acc.name.is_empty() {
                return Err(LiteAuthError::InvalidInput(
                    "Imported account has empty issuer and name".into(),
                ));
            }
            validate_otp_params(acc.otp_type, acc.digits, acc.period)?;
            // Use canonicalize (not min-length check) so legacy backups with shorter keys restore cleanly.
            let normalized_secret = canonicalize_base32_secret(&acc.secret)?;
            acc.secret = (*normalized_secret).clone();
            if acc.id.trim().is_empty() || !seen_ids.insert(acc.id.clone()) {
                acc.id = uuid::Uuid::new_v4().to_string();
                seen_ids.insert(acc.id.clone());
            }
            validated_accounts.push(acc);
        }

        let mut next_data = self.require_unlocked()?.data.clone();
        let added_count = if replace_existing {
            let count = validated_accounts.len();
            next_data.accounts = validated_accounts;
            next_data.schema_version = CURRENT_SCHEMA_VERSION;
            count
        } else {
            let mut existing_ids: HashSet<String> =
                next_data.accounts.iter().map(|a| a.id.clone()).collect();
            let mut seen_fingerprints = collect_secret_fingerprints(&next_data.accounts);
            let mut next_order = next_data
                .accounts
                .iter()
                .map(|a| a.order)
                .max()
                .map_or(0, |m| m + 1);
            let mut count = 0;

            for mut acc in validated_accounts {
                let fp = account_secret_fingerprint(&acc.secret, acc.otp_type)?;
                if !seen_fingerprints.insert(fp) {
                    continue;
                }
                if existing_ids.contains(&acc.id) || acc.id.is_empty() {
                    acc.id = uuid::Uuid::new_v4().to_string();
                }
                existing_ids.insert(acc.id.clone());
                acc.order = next_order;
                next_order += 1;
                next_data.accounts.push(acc);
                count += 1;
            }
            count
        };

        self.persist_data(&next_data)?;
        self.require_unlocked_mut()?.data = next_data;
        Ok(added_count)
    }

    fn verify_current_master_password_if_enabled(&self, supplied: Option<&str>) -> Result<()> {
        let state = self.require_unlocked()?;
        if let ActiveKey::MasterPassword { key, salt, kdf } = &state.key {
            let pw = supplied.ok_or(LiteAuthError::WrongPassword)?;
            let derived = crate::vault::crypto::derive_key_argon2id(pw, salt, *kdf)?;
            if !constant_time_eq(&*derived, &**key) {
                return Err(LiteAuthError::WrongPassword);
            }
        }
        Ok(())
    }

    fn require_unlocked(&self) -> Result<&UnlockedVault> {
        self.unlocked.as_ref().ok_or(LiteAuthError::VaultLocked)
    }

    fn require_unlocked_mut(&mut self) -> Result<&mut UnlockedVault> {
        self.unlocked.as_mut().ok_or(LiteAuthError::VaultLocked)
    }

    fn persist_data(&self, data: &VaultData) -> Result<()> {
        let state = self.require_unlocked()?;
        let plaintext = serialize_vault_data(data)?;
        let envelope = match &state.key {
            ActiveKey::Dpapi { dek } => {
                encrypt_vault_dpapi(&plaintext, dek, self.protector.as_ref())?
            }
            ActiveKey::MasterPassword { key, salt, kdf } => {
                encrypt_vault_with_derived_key(&plaintext, key, salt, *kdf)?
            }
        };
        self.storage.save_envelope(&envelope)
    }
}

pub fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn validate_and_build_record(input: AddAccountInput, now_sec: u64) -> Result<AccountRecord> {
    let issuer = sanitize_text(&input.issuer, MAX_TEXT_FIELD_LEN, "Issuer")?;
    let name = sanitize_text(&input.name, MAX_TEXT_FIELD_LEN, "Account name")?;
    let note = sanitize_text(&input.note, MAX_NOTE_LEN, "Note")?;
    if issuer.is_empty() && name.is_empty() {
        return Err(LiteAuthError::InvalidInput(
            "Account name or issuer is required".into(),
        ));
    }

    validate_otp_params(input.otp_type, input.digits, input.period)?;
    let secret = normalize_base32_secret(&input.secret)?;

    Ok(AccountRecord {
        id: uuid::Uuid::new_v4().to_string(),
        issuer,
        name,
        note,
        secret: (*secret).clone(),
        otp_type: input.otp_type,
        algorithm: input.algorithm,
        digits: input.digits,
        period: input.period,
        counter: input.counter,
        pinned: false,
        order: 0,
        last_used_at: 0,
        created_at: now_sec,
        updated_at: now_sec,
    })
}

/// Computes a non-reversible SHA-256 fingerprint over `(otp_type, decoded_raw_secret_bytes)`
/// so deduplication handles equivalent Base32 encodings without holding duplicate raw secrets in sets.
fn account_secret_fingerprint(secret: &str, otp_type: OtpType) -> Result<[u8; 32]> {
    use sha2::{Digest, Sha256};

    let raw_bytes = decode_base32_secret(secret)?;
    let type_tag: u8 = match otp_type {
        OtpType::Totp => 1,
        OtpType::Hotp => 2,
    };
    let mut hasher = Sha256::new();
    hasher.update([type_tag]);
    hasher.update(raw_bytes.as_slice());
    let digest = hasher.finalize_reset();
    // Overwrite internal 64-byte SHA-256 block buffer before dropping hasher
    hasher.update([0u8; 64]);
    let _ = hasher.finalize_reset();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    Ok(out)
}

fn collect_secret_fingerprints(accounts: &[AccountRecord]) -> HashSet<[u8; 32]> {
    let mut set = HashSet::with_capacity(accounts.len());
    for rec in accounts {
        if let Ok(fp) = account_secret_fingerprint(&rec.secret, rec.otp_type) {
            set.insert(fp);
        }
    }
    set
}

fn sanitize_text(raw: &str, max_len: usize, field_name: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > max_len {
        return Err(LiteAuthError::InvalidInput(format!(
            "{field_name} exceeds maximum length of {max_len} characters"
        )));
    }
    Ok(trimmed.to_string())
}

fn build_otp_view(rec: &AccountRecord, now_ms: u64) -> Result<AccountOtpView> {
    let (code, remaining_ms, period_ms, is_expiring) = match rec.otp_type {
        OtpType::Totp => {
            let snap = generate_totp(&rec.secret, now_ms, rec.algorithm, rec.digits, rec.period)?;
            (
                snap.code,
                snap.remaining_ms,
                snap.period_ms,
                snap.is_expiring,
            )
        }
        OtpType::Hotp => {
            let code = generate_hotp(&rec.secret, rec.counter, rec.algorithm, rec.digits)?;
            (code, 0, 0, false)
        }
    };

    Ok(AccountOtpView {
        id: rec.id.clone(),
        issuer: rec.issuer.clone(),
        name: rec.name.clone(),
        note: rec.note.clone(),
        otp_type: rec.otp_type,
        algorithm: rec.algorithm,
        digits: rec.digits,
        period: rec.period,
        counter: rec.counter,
        pinned: rec.pinned,
        order: rec.order,
        last_used_at: rec.last_used_at,
        created_at: rec.created_at,
        updated_at: rec.updated_at,
        code,
        remaining_ms,
        period_ms,
        is_expiring,
    })
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::otp::OtpAlgorithm;
    use crate::vault::crypto::default_key_protector;

    fn make_service(dir: &tempfile::TempDir) -> VaultService {
        VaultService::new(
            VaultStorage::new(dir.path().join("vault.dat")),
            default_key_protector(),
            KdfParams::fast_for_test(),
        )
        .unwrap()
    }

    fn sample_input(name: &str) -> AddAccountInput {
        AddAccountInput {
            issuer: "GitHub".into(),
            name: name.into(),
            note: "Main account".into(),
            secret: "JBSWY3DPEHPK3PXP".into(),
            otp_type: OtpType::Totp,
            algorithm: OtpAlgorithm::Sha1,
            digits: 6,
            period: 30,
            counter: 0,
        }
    }

    #[test]
    fn crud_rename_preserves_secret_and_persists_across_restart() {
        let dir = tempfile::tempdir().unwrap();
        let now_ms = 1_700_000_000_000;

        let id = {
            let mut svc = make_service(&dir);
            let added = svc
                .add_account(sample_input("alice@example.com"), now_ms)
                .unwrap();
            let orig_code = added.code.clone();

            // Rename + pin does NOT alter OTP code or secret
            let edited = svc
                .update_account(
                    UpdateAccountInput {
                        id: added.id.clone(),
                        issuer: "GitHub Enterprise".into(),
                        name: "alice-work".into(),
                        note: "Updated note".into(),
                        pinned: true,
                    },
                    now_ms,
                )
                .unwrap();
            assert_eq!(edited.code, orig_code);
            assert_eq!(edited.issuer, "GitHub Enterprise");
            assert!(edited.pinned);
            added.id
        };

        // Reopen from disk — verify zero plaintext on disk and full data restored
        let disk_contents = std::fs::read_to_string(dir.path().join("vault.dat")).unwrap();
        assert!(!disk_contents.contains("JBSWY3DPEHPK3PXP"));
        assert!(!disk_contents.contains("GitHub Enterprise"));
        assert!(!disk_contents.contains("alice-work"));

        let svc2 = make_service(&dir);
        let list = svc2.list_accounts(now_ms).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, id);
        assert_eq!(list[0].issuer, "GitHub Enterprise");
        assert!(list[0].pinned);
    }

    #[test]
    fn master_password_lock_blocks_all_reads_until_unlocked() {
        let dir = tempfile::tempdir().unwrap();
        let now_ms = 1_700_000_000_000;
        let mut svc = make_service(&dir);
        let acc = svc.add_account(sample_input("alice"), now_ms).unwrap();

        svc.set_master_password(None, "strong-pass-123").unwrap();
        assert_eq!(svc.auth_mode(), AuthMode::MasterPassword);

        // Lock clears memory and blocks reads/reveals
        let status = svc.lock();
        assert!(!status.unlocked);
        assert!(matches!(
            svc.list_accounts(now_ms),
            Err(LiteAuthError::VaultLocked)
        ));
        assert!(matches!(
            svc.get_current_otp_code(&acc.id, now_ms),
            Err(LiteAuthError::VaultLocked)
        ));

        // Wrong password fails
        assert!(matches!(
            svc.unlock_with_password("wrong-pass"),
            Err(LiteAuthError::WrongPassword)
        ));

        // Correct password unlocks
        let unlocked = svc.unlock_with_password("strong-pass-123").unwrap();
        assert!(unlocked.unlocked);
        assert_eq!(svc.list_accounts(now_ms).unwrap().len(), 1);

        // Reveal requires master password verification
        assert!(matches!(
            svc.reveal_account_secret(&acc.id, Some("bad")),
            Err(LiteAuthError::WrongPassword)
        ));
        let revealed = svc
            .reveal_account_secret(&acc.id, Some("strong-pass-123"))
            .unwrap();
        assert_eq!(revealed.secret, "JBSWY3DPEHPK3PXP");
        assert!(revealed.otpauth_uri.starts_with("otpauth://totp/"));
        assert!(revealed.qr_svg.contains("<svg"));
    }

    #[test]
    fn hotp_increment_and_reorder_and_backup_restore() {
        let dir = tempfile::tempdir().unwrap();
        let now_ms = 1_700_000_000_000;
        let mut svc = make_service(&dir);

        let a1 = svc.add_account(sample_input("first"), now_ms).unwrap();
        let mut hotp_in = sample_input("hotp-user");
        hotp_in.otp_type = OtpType::Hotp;
        let a2 = svc.add_account(hotp_in, now_ms).unwrap();
        let code0 = a2.code.clone();

        let a2_next = svc.increment_hotp(&a2.id, now_ms).unwrap();
        assert_eq!(a2_next.counter, 1);
        assert_ne!(a2_next.code, code0);

        svc.reorder_accounts(&[a2.id.clone(), a1.id.clone()])
            .unwrap();
        let reordered = svc.list_accounts(now_ms).unwrap();
        assert_eq!(reordered[0].id, a2.id);
        assert_eq!(reordered[1].id, a1.id);

        // Export encrypted backup, delete all, restore
        let backup = svc.export_backup("export-secret-99").unwrap();
        svc.delete_account(&a1.id).unwrap();
        svc.delete_account(&a2.id).unwrap();
        assert!(svc.list_accounts(now_ms).unwrap().is_empty());

        let count = svc
            .import_backup(&backup, "export-secret-99", false)
            .unwrap();
        assert_eq!(count, 2);
        assert_eq!(svc.list_accounts(now_ms).unwrap().len(), 2);
    }

    #[test]
    fn deduplicates_accounts_by_secret_and_otp_type() {
        let dir = tempfile::tempdir().unwrap();
        let now_ms = 1_700_000_000_000;
        let mut svc = make_service(&dir);

        svc.add_account(sample_input("alice"), now_ms).unwrap();

        // Same secret with spaces/lowercase/padding and same otp_type (Totp) -> rejected
        let mut dup = sample_input("alice-dup");
        dup.secret = "jbsw y3dp-ehpk 3pxp====".into();
        assert!(matches!(
            svc.add_account(dup, now_ms),
            Err(LiteAuthError::DuplicateAccount)
        ));

        // Same secret with DIFFERENT otp_type (Hotp) -> allowed
        let mut hotp_same_secret = sample_input("alice-hotp");
        hotp_same_secret.otp_type = OtpType::Hotp;
        svc.add_account(hotp_same_secret, now_ms).unwrap();

        // Batch with 1 duplicate and 1 unique -> skips duplicate, inserts unique
        let mut unique = sample_input("bob");
        unique.secret = "KRSXG5CTMVRXEZLU".into();
        let created = svc
            .add_accounts_batch(vec![sample_input("dup-again"), unique], now_ms)
            .unwrap();
        assert_eq!(created.len(), 1);
        assert_eq!(created[0].name, "bob");
        assert_eq!(svc.list_accounts(now_ms).unwrap().len(), 3);

        // Batch with ONLY duplicates -> DuplicateAccount error
        assert!(matches!(
            svc.add_accounts_batch(vec![sample_input("dup-only")], now_ms),
            Err(LiteAuthError::DuplicateAccount)
        ));
    }

    #[test]
    fn records_last_used_at_and_sorts_recent_first_for_popup() {
        let dir = tempfile::tempdir().unwrap();
        let now_ms = 1_700_000_000_000;
        let mut svc = make_service(&dir);

        let a1 = svc.add_account(sample_input("first"), now_ms).unwrap();
        let mut second_in = sample_input("second");
        second_in.secret = "KRSXG5CTMVRXEZLU".into();
        let a2 = svc.add_account(second_in, now_ms).unwrap();

        // Mark second account used later -> appears first when sort_recent = true
        svc.record_account_used(&a2.id, now_ms + 50_000).unwrap();

        let manual = svc.list_accounts_sorted(now_ms + 60_000, false).unwrap();
        assert_eq!(manual[0].id, a1.id);
        assert_eq!(manual[1].id, a2.id);

        let recent = svc.list_accounts_sorted(now_ms + 60_000, true).unwrap();
        assert_eq!(recent[0].id, a2.id);
        assert_eq!(recent[0].last_used_at, (now_ms + 50_000) / 1_000);
        assert_eq!(recent[1].id, a1.id);
        assert_eq!(recent[1].last_used_at, 0);

        // Verify persistence across restart
        let svc2 = make_service(&dir);
        let restored = svc2.list_accounts_sorted(now_ms + 60_000, true).unwrap();
        assert_eq!(restored[0].id, a2.id);
        assert_eq!(restored[0].last_used_at, (now_ms + 50_000) / 1_000);
    }
}
