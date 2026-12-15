use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use data_encoding::BASE64;
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{LiteAuthError, Result};
use crate::vault::model::AuthMode;

pub const ENVELOPE_MAGIC: &str = "LITEAUTH";
pub const ENVELOPE_FORMAT_VERSION: u32 = 1;
pub const BACKUP_MAGIC: &str = "LITEAUTH_BACKUP";
pub const KEY_LEN: usize = 32;
pub const SALT_LEN: usize = 16;
pub const NONCE_LEN: usize = 12;

/// Production OWASP-aligned Argon2id parameters (64 MiB, 3 iterations, 1 lane).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        Self {
            m_cost_kib: 65_536,
            t_cost: 3,
            p_cost: 1,
        }
    }
}

impl KdfParams {
    #[cfg(test)]
    pub fn fast_for_test() -> Self {
        Self {
            m_cost_kib: 1_024,
            t_cost: 1,
            p_cost: 1,
        }
    }

    pub fn validate(self) -> Result<()> {
        if self.m_cost_kib < 1_024 || self.m_cost_kib > 524_288 {
            return Err(LiteAuthError::VaultCorrupted);
        }
        if self.t_cost == 0 || self.t_cost > 20 {
            return Err(LiteAuthError::VaultCorrupted);
        }
        if self.p_cost == 0 || self.p_cost > 16 {
            return Err(LiteAuthError::VaultCorrupted);
        }
        Ok(())
    }
}

/// Encrypted vault file envelope written to disk. Contains ZERO plaintext user data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultEnvelope {
    pub magic: String,
    pub format_version: u32,
    pub auth_mode: AuthMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kdf: Option<KdfParams>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub salt_b64: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrapped_dek_b64: Option<String>,
    pub nonce_b64: String,
    pub ciphertext_b64: String,
}

impl VaultEnvelope {
    fn aad_bytes(&self) -> Vec<u8> {
        let mode = match self.auth_mode {
            AuthMode::Dpapi => "dpapi",
            AuthMode::MasterPassword => "master_password",
        };
        let kdf_str = self
            .kdf
            .map(|k| format!("{}:{}:{}", k.m_cost_kib, k.t_cost, k.p_cost))
            .unwrap_or_default();
        format!(
            "{}|{}|{}|{}|{}",
            self.magic,
            self.format_version,
            mode,
            kdf_str,
            self.salt_b64.as_deref().unwrap_or("")
        )
        .into_bytes()
    }
}

/// Platform key protection abstraction (Windows DPAPI in production; mockable in tests).
pub trait KeyProtector: Send + Sync {
    fn protect(&self, plaintext: &[u8]) -> Result<Vec<u8>>;
    fn unprotect(&self, protected: &[u8]) -> Result<Zeroizing<Vec<u8>>>;
}

/// Windows DPAPI implementation using `CryptProtectData` / `CryptUnprotectData`
/// bound to the current Windows user account (`CRYPTPROTECT_UI_FORBIDDEN`).
#[cfg(windows)]
pub struct WindowsDpapiProtector;

#[cfg(windows)]
impl KeyProtector for WindowsDpapiProtector {
    fn protect(&self, plaintext: &[u8]) -> Result<Vec<u8>> {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{
            CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        };

        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(plaintext.len()).map_err(|_| LiteAuthError::CryptoError)?,
            pbData: plaintext.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };

        // SAFETY: `in_blob` points to valid slice memory for the duration of the call;
        // `out_blob` is allocated by Windows and freed via `LocalFree` immediately after copy.
        let ok = unsafe {
            CryptProtectData(
                &in_blob,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pbData.is_null() {
            return Err(LiteAuthError::CryptoError);
        }

        let protected = unsafe {
            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let vec = slice.to_vec();
            LocalFree(out_blob.pbData as _);
            vec
        };

        Ok(protected)
    }

    fn unprotect(&self, protected: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{
            CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        };
        use zeroize::Zeroize;

        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(protected.len()).map_err(|_| LiteAuthError::CryptoError)?,
            pbData: protected.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };

        // SAFETY: `in_blob` is valid for call duration; `out_blob` is zeroized before `LocalFree`.
        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pbData.is_null() {
            return Err(LiteAuthError::CryptoError);
        }

        let plaintext = unsafe {
            let slice = std::slice::from_raw_parts_mut(out_blob.pbData, out_blob.cbData as usize);
            let vec = Zeroizing::new(slice.to_vec());
            slice.zeroize();
            LocalFree(out_blob.pbData as _);
            vec
        };

        Ok(plaintext)
    }
}

/// Wraps plaintext bytes with a 256-bit key using AES-256-GCM and a fresh 96-bit nonce.
#[cfg(not(windows))]
fn wrap_with_key(wrapping_key: &[u8; KEY_LEN], plaintext: &[u8]) -> Result<Vec<u8>> {
    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let cipher = Aes256Gcm::new_from_slice(wrapping_key).map_err(|_| LiteAuthError::CryptoError)?;
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), plaintext)
        .map_err(|_| LiteAuthError::CryptoError)?;
    let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Unwraps bytes previously protected by `wrap_with_key`.
#[cfg(not(windows))]
fn unwrap_with_key(wrapping_key: &[u8; KEY_LEN], protected: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if protected.len() <= NONCE_LEN {
        return Err(LiteAuthError::VaultCorrupted);
    }
    let (nonce_bytes, ct) = protected.split_at(NONCE_LEN);
    let cipher = Aes256Gcm::new_from_slice(wrapping_key).map_err(|_| LiteAuthError::CryptoError)?;
    let pt = cipher
        .decrypt(Nonce::from_slice(nonce_bytes), ct)
        .map_err(|_| LiteAuthError::CryptoError)?;
    Ok(Zeroizing::new(pt))
}

#[cfg(unix)]
enum ExistingKeyRead {
    Found(Zeroizing<[u8; KEY_LEN]>),
    NotFound,
}

/// Unix per-user device key protector storing a randomly generated 256-bit key
/// with strict owner-only permissions (`0700` dir / `0600` file) under the local user data dir.
#[cfg(unix)]
pub struct UnixKeyFileProtector {
    key_path: Option<std::path::PathBuf>,
    init_lock: std::sync::Mutex<()>,
}

#[cfg(unix)]
impl UnixKeyFileProtector {
    pub fn new(key_path: std::path::PathBuf) -> Self {
        Self {
            key_path: Some(key_path),
            init_lock: std::sync::Mutex::new(()),
        }
    }

    pub fn default_user_key() -> Self {
        let key_path = directories::BaseDirs::new()
            .map(|b| b.data_local_dir().join("LiteAuth").join(".device.key"));
        Self {
            key_path,
            init_lock: std::sync::Mutex::new(()),
        }
    }

    fn try_read_existing_key(path: &std::path::Path) -> Result<ExistingKeyRead> {
        use std::io::Read;
        use std::os::unix::fs::PermissionsExt;

        let link_meta = match std::fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(ExistingKeyRead::NotFound);
            }
            Err(_) => return Err(LiteAuthError::CryptoError),
        };
        if link_meta.file_type().is_symlink() || !link_meta.file_type().is_file() {
            return Err(LiteAuthError::CryptoError);
        }

        let file = std::fs::OpenOptions::new()
            .read(true)
            .open(path)
            .map_err(|_| LiteAuthError::CryptoError)?;
        let meta = file.metadata().map_err(|_| LiteAuthError::CryptoError)?;
        if !meta.file_type().is_file() || (meta.permissions().mode() & 0o077) != 0 {
            return Err(LiteAuthError::CryptoError);
        }

        let mut raw = Zeroizing::new(Vec::with_capacity(KEY_LEN + 1));
        file.take((KEY_LEN + 1) as u64)
            .read_to_end(&mut raw)
            .map_err(|_| LiteAuthError::CryptoError)?;
        if raw.len() != KEY_LEN {
            return Err(LiteAuthError::VaultCorrupted);
        }

        let mut key = Zeroizing::new([0u8; KEY_LEN]);
        key.copy_from_slice(&raw);
        Ok(ExistingKeyRead::Found(key))
    }

    fn read_required_key(path: &std::path::Path) -> Result<Zeroizing<[u8; KEY_LEN]>> {
        match Self::try_read_existing_key(path)? {
            ExistingKeyRead::Found(key) => Ok(key),
            ExistingKeyRead::NotFound => Err(LiteAuthError::CryptoError),
        }
    }

    fn ensure_private_dir(parent: &std::path::Path) -> Result<()> {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

        if parent.as_os_str().is_empty() {
            return Ok(());
        }
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)
            .map_err(|_| LiteAuthError::CryptoError)?;
        let meta = std::fs::symlink_metadata(parent).map_err(|_| LiteAuthError::CryptoError)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return Err(LiteAuthError::CryptoError);
        }
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
            .map_err(|_| LiteAuthError::CryptoError)
    }

    fn write_private_file(target: &std::path::Path, key: &[u8; KEY_LEN]) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(target)?;
        if let Err(e) = file
            .set_permissions(std::fs::Permissions::from_mode(0o600))
            .and_then(|()| file.write_all(key))
            .and_then(|()| file.sync_all())
        {
            let _ = std::fs::remove_file(target);
            return Err(e);
        }
        Ok(())
    }

    fn sync_parent_dir(parent: &std::path::Path) {
        let dir_path = if parent.as_os_str().is_empty() {
            std::path::Path::new(".")
        } else {
            parent
        };
        if let Ok(dir) = std::fs::File::open(dir_path) {
            let _ = dir.sync_all();
        }
    }

    fn create_key_file_fallback(
        path: &std::path::Path,
        parent: &std::path::Path,
        key: Zeroizing<[u8; KEY_LEN]>,
    ) -> Result<Zeroizing<[u8; KEY_LEN]>> {
        match Self::write_private_file(path, &key) {
            Ok(()) => {
                Self::sync_parent_dir(parent);
                Ok(key)
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                Self::read_required_key(path)
            }
            Err(_) => Err(LiteAuthError::CryptoError),
        }
    }

    fn create_key_file(path: &std::path::Path) -> Result<Zeroizing<[u8; KEY_LEN]>> {
        let parent = path.parent().unwrap_or_else(|| std::path::Path::new(""));
        Self::ensure_private_dir(parent)?;

        let key = generate_random_key();
        let tmp_path = parent.join(format!(".device.key.{}.tmp", uuid::Uuid::new_v4()));
        Self::write_private_file(&tmp_path, &key).map_err(|_| LiteAuthError::CryptoError)?;

        // Atomically link into place without ever overwriting an existing key file
        match std::fs::hard_link(&tmp_path, path) {
            Ok(()) => {
                let _ = std::fs::remove_file(&tmp_path);
                Self::sync_parent_dir(parent);
                Ok(key)
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let _ = std::fs::remove_file(&tmp_path);
                Self::read_required_key(path)
            }
            Err(_) => {
                let _ = std::fs::remove_file(&tmp_path);
                Self::create_key_file_fallback(path, parent, key)
            }
        }
    }

    fn load_existing_key(&self) -> Result<Zeroizing<[u8; KEY_LEN]>> {
        let path = self.key_path.as_deref().ok_or(LiteAuthError::CryptoError)?;
        let _guard = self
            .init_lock
            .lock()
            .map_err(|_| LiteAuthError::CryptoError)?;
        Self::read_required_key(path)
    }

    fn load_or_create_key(&self) -> Result<Zeroizing<[u8; KEY_LEN]>> {
        let path = self.key_path.as_deref().ok_or(LiteAuthError::CryptoError)?;
        let _guard = self
            .init_lock
            .lock()
            .map_err(|_| LiteAuthError::CryptoError)?;
        match Self::try_read_existing_key(path)? {
            ExistingKeyRead::Found(key) => Ok(key),
            ExistingKeyRead::NotFound => Self::create_key_file(path),
        }
    }
}

#[cfg(unix)]
impl KeyProtector for UnixKeyFileProtector {
    fn protect(&self, plaintext: &[u8]) -> Result<Vec<u8>> {
        let key = self.load_or_create_key()?;
        wrap_with_key(&key, plaintext)
    }

    fn unprotect(&self, protected: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let key = self.load_existing_key()?;
        unwrap_with_key(&key, protected)
    }
}

/// Deterministic software protector for non-Windows unit/integration tests only.
#[cfg(all(not(windows), any(test, not(unix))))]
pub struct LocalTestKeyProtector {
    wrapping_key: Zeroizing<[u8; KEY_LEN]>,
}

#[cfg(all(not(windows), any(test, not(unix))))]
impl Default for LocalTestKeyProtector {
    fn default() -> Self {
        Self::new_with_key([0x5A; KEY_LEN])
    }
}

#[cfg(all(not(windows), any(test, not(unix))))]
impl LocalTestKeyProtector {
    pub fn new_with_key(key: [u8; KEY_LEN]) -> Self {
        Self {
            wrapping_key: Zeroizing::new(key),
        }
    }
}

#[cfg(all(not(windows), any(test, not(unix))))]
impl KeyProtector for LocalTestKeyProtector {
    fn protect(&self, plaintext: &[u8]) -> Result<Vec<u8>> {
        wrap_with_key(&self.wrapping_key, plaintext)
    }

    fn unprotect(&self, protected: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        unwrap_with_key(&self.wrapping_key, protected)
    }
}

pub fn default_key_protector() -> Box<dyn KeyProtector> {
    #[cfg(windows)]
    {
        Box::new(WindowsDpapiProtector)
    }
    #[cfg(all(unix, not(test)))]
    {
        Box::new(UnixKeyFileProtector::default_user_key())
    }
    #[cfg(all(not(windows), any(test, not(unix))))]
    {
        Box::new(LocalTestKeyProtector::default())
    }
}

pub fn generate_random_key() -> Zeroizing<[u8; KEY_LEN]> {
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    OsRng.fill_bytes(&mut *key);
    key
}

pub fn derive_key_argon2id(
    password: &str,
    salt: &[u8],
    kdf: KdfParams,
) -> Result<Zeroizing<[u8; KEY_LEN]>> {
    if password.is_empty() {
        return Err(LiteAuthError::InvalidInput(
            "Password cannot be empty".into(),
        ));
    }
    kdf.validate()?;
    let params = Params::new(kdf.m_cost_kib, kdf.t_cost, kdf.p_cost, Some(KEY_LEN))
        .map_err(|_| LiteAuthError::CryptoError)?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut derived = Zeroizing::new([0u8; KEY_LEN]);
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut *derived)
        .map_err(|_| LiteAuthError::CryptoError)?;
    Ok(derived)
}

/// Encrypts vault JSON bytes under DPAPI mode (random 256-bit DEK wrapped by DPAPI).
pub fn encrypt_vault_dpapi(
    plaintext: &[u8],
    dek: &[u8; KEY_LEN],
    protector: &dyn KeyProtector,
) -> Result<VaultEnvelope> {
    let wrapped_dek = protector.protect(dek)?;
    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);

    let mut envelope = VaultEnvelope {
        magic: ENVELOPE_MAGIC.to_string(),
        format_version: ENVELOPE_FORMAT_VERSION,
        auth_mode: AuthMode::Dpapi,
        kdf: None,
        salt_b64: None,
        wrapped_dek_b64: Some(BASE64.encode(&wrapped_dek)),
        nonce_b64: BASE64.encode(&nonce_bytes),
        ciphertext_b64: String::new(),
    };

    let aad = envelope.aad_bytes();
    let cipher = Aes256Gcm::new_from_slice(dek).map_err(|_| LiteAuthError::CryptoError)?;
    let ct = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| LiteAuthError::CryptoError)?;

    envelope.ciphertext_b64 = BASE64.encode(&ct);
    Ok(envelope)
}

/// Encrypts vault JSON bytes under MasterPassword mode (Argon2id key derivation).
pub fn encrypt_vault_with_password(
    plaintext: &[u8],
    password: &str,
    kdf: KdfParams,
) -> Result<(VaultEnvelope, Zeroizing<[u8; KEY_LEN]>, Vec<u8>)> {
    let mut salt = vec![0u8; SALT_LEN];
    OsRng.fill_bytes(&mut salt);
    let key = derive_key_argon2id(password, &salt, kdf)?;
    let envelope = encrypt_vault_with_derived_key(plaintext, &key, &salt, kdf)?;
    Ok((envelope, key, salt))
}

/// Re-encrypts vault JSON bytes using an already-derived Argon2id key and salt (with a fresh nonce!).
pub fn encrypt_vault_with_derived_key(
    plaintext: &[u8],
    key: &[u8; KEY_LEN],
    salt: &[u8],
    kdf: KdfParams,
) -> Result<VaultEnvelope> {
    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);

    let mut envelope = VaultEnvelope {
        magic: ENVELOPE_MAGIC.to_string(),
        format_version: ENVELOPE_FORMAT_VERSION,
        auth_mode: AuthMode::MasterPassword,
        kdf: Some(kdf),
        salt_b64: Some(BASE64.encode(salt)),
        wrapped_dek_b64: None,
        nonce_b64: BASE64.encode(&nonce_bytes),
        ciphertext_b64: String::new(),
    };

    let aad = envelope.aad_bytes();
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| LiteAuthError::CryptoError)?;
    let ct = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| LiteAuthError::CryptoError)?;

    envelope.ciphertext_b64 = BASE64.encode(&ct);
    Ok(envelope)
}

pub struct DecryptedVaultMaterial {
    pub plaintext: Zeroizing<Vec<u8>>,
    pub key: Zeroizing<[u8; KEY_LEN]>,
    pub salt: Option<Vec<u8>>,
    pub kdf: Option<KdfParams>,
}

/// Decrypts a DPAPI-protected vault envelope.
pub fn decrypt_vault_dpapi(
    envelope: &VaultEnvelope,
    protector: &dyn KeyProtector,
) -> Result<DecryptedVaultMaterial> {
    validate_envelope_header(envelope, ENVELOPE_MAGIC)?;
    if envelope.auth_mode != AuthMode::Dpapi {
        return Err(LiteAuthError::VaultLocked);
    }

    let wrapped_b64 = envelope
        .wrapped_dek_b64
        .as_deref()
        .ok_or(LiteAuthError::VaultCorrupted)?;
    let wrapped_bytes = BASE64
        .decode(wrapped_b64.as_bytes())
        .map_err(|_| LiteAuthError::VaultCorrupted)?;
    let unwrapped = protector.unprotect(&wrapped_bytes)?;
    if unwrapped.len() != KEY_LEN {
        return Err(LiteAuthError::VaultCorrupted);
    }
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    key.copy_from_slice(&unwrapped);

    let plaintext = decrypt_envelope_ciphertext(envelope, &key, LiteAuthError::VaultCorrupted)?;
    Ok(DecryptedVaultMaterial {
        plaintext,
        key,
        salt: None,
        kdf: None,
    })
}

/// Decrypts a MasterPassword-protected vault envelope (or `.liteauth` backup envelope).
pub fn decrypt_vault_with_password(
    envelope: &VaultEnvelope,
    password: &str,
    expected_magic: &str,
) -> Result<DecryptedVaultMaterial> {
    validate_envelope_header(envelope, expected_magic)?;
    if envelope.auth_mode != AuthMode::MasterPassword {
        return Err(LiteAuthError::VaultCorrupted);
    }

    let kdf = envelope.kdf.ok_or(LiteAuthError::VaultCorrupted)?;
    let salt_b64 = envelope
        .salt_b64
        .as_deref()
        .ok_or(LiteAuthError::VaultCorrupted)?;
    let salt = BASE64
        .decode(salt_b64.as_bytes())
        .map_err(|_| LiteAuthError::VaultCorrupted)?;
    if salt.len() < 8 {
        return Err(LiteAuthError::VaultCorrupted);
    }

    let key = derive_key_argon2id(password, &salt, kdf)?;
    let plaintext = decrypt_envelope_ciphertext(envelope, &key, LiteAuthError::WrongPassword)?;
    Ok(DecryptedVaultMaterial {
        plaintext,
        key,
        salt: Some(salt),
        kdf: Some(kdf),
    })
}

/// Exports an encrypted `.liteauth` backup payload using Argon2id + AES-256-GCM.
pub fn export_encrypted_backup(
    plaintext: &[u8],
    passphrase: &str,
    kdf: KdfParams,
) -> Result<Vec<u8>> {
    if passphrase.chars().count() < 6 {
        return Err(LiteAuthError::InvalidInput(
            "Backup passphrase must be at least 6 characters".into(),
        ));
    }
    let mut salt = vec![0u8; SALT_LEN];
    OsRng.fill_bytes(&mut salt);
    let key = derive_key_argon2id(passphrase, &salt, kdf)?;

    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);

    let mut envelope = VaultEnvelope {
        magic: BACKUP_MAGIC.to_string(),
        format_version: ENVELOPE_FORMAT_VERSION,
        auth_mode: AuthMode::MasterPassword,
        kdf: Some(kdf),
        salt_b64: Some(BASE64.encode(&salt)),
        wrapped_dek_b64: None,
        nonce_b64: BASE64.encode(&nonce_bytes),
        ciphertext_b64: String::new(),
    };

    let aad = envelope.aad_bytes();
    let cipher = Aes256Gcm::new_from_slice(&*key).map_err(|_| LiteAuthError::CryptoError)?;
    let ct = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| LiteAuthError::CryptoError)?;
    envelope.ciphertext_b64 = BASE64.encode(&ct);

    serde_json::to_vec_pretty(&envelope).map_err(|_| LiteAuthError::CryptoError)
}

/// Imports and decrypts an encrypted `.liteauth` backup file.
pub fn import_encrypted_backup(
    backup_bytes: &[u8],
    passphrase: &str,
) -> Result<Zeroizing<Vec<u8>>> {
    let envelope: VaultEnvelope =
        serde_json::from_slice(backup_bytes).map_err(|_| LiteAuthError::VaultCorrupted)?;
    let decrypted = decrypt_vault_with_password(&envelope, passphrase, BACKUP_MAGIC)?;
    Ok(decrypted.plaintext)
}

fn validate_envelope_header(envelope: &VaultEnvelope, expected_magic: &str) -> Result<()> {
    if envelope.magic != expected_magic {
        return Err(LiteAuthError::VaultCorrupted);
    }
    if envelope.format_version != ENVELOPE_FORMAT_VERSION {
        return Err(LiteAuthError::UnsupportedSchemaVersion(
            envelope.format_version,
        ));
    }
    Ok(())
}

fn decrypt_envelope_ciphertext(
    envelope: &VaultEnvelope,
    key: &[u8; KEY_LEN],
    auth_error: LiteAuthError,
) -> Result<Zeroizing<Vec<u8>>> {
    let nonce_bytes = BASE64
        .decode(envelope.nonce_b64.as_bytes())
        .map_err(|_| LiteAuthError::VaultCorrupted)?;
    if nonce_bytes.len() != NONCE_LEN {
        return Err(LiteAuthError::VaultCorrupted);
    }
    let ciphertext = BASE64
        .decode(envelope.ciphertext_b64.as_bytes())
        .map_err(|_| LiteAuthError::VaultCorrupted)?;
    let aad = envelope.aad_bytes();

    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| LiteAuthError::CryptoError)?;
    let plaintext = cipher
        .decrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &ciphertext,
                aad: &aad,
            },
        )
        .map_err(|_| auth_error)?;

    Ok(Zeroizing::new(plaintext))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_encrypt_decrypt_roundtrip_and_no_plaintext_leak() {
        let protector = default_key_protector();
        let dek = generate_random_key();
        let secret_payload = br#"{"issuer":"GitHub","secret":"JBSWY3DPEHPK3PXP"}"#;

        let envelope = encrypt_vault_dpapi(secret_payload, &dek, protector.as_ref()).unwrap();
        let serialized = serde_json::to_string(&envelope).unwrap();
        assert!(!serialized.contains("GitHub"));
        assert!(!serialized.contains("JBSWY3DPEHPK3PXP"));

        let decrypted = decrypt_vault_dpapi(&envelope, protector.as_ref()).unwrap();
        assert_eq!(decrypted.plaintext.as_slice(), secret_payload);
    }

    #[test]
    fn password_encrypt_decrypt_and_wrong_password_rejected() {
        let payload = br#"{"accounts":[{"name":"alice"}]}"#;
        let kdf = KdfParams::fast_for_test();
        let (envelope, _key, _salt) =
            encrypt_vault_with_password(payload, "correct-horse-battery", kdf).unwrap();

        let ok = decrypt_vault_with_password(&envelope, "correct-horse-battery", ENVELOPE_MAGIC)
            .unwrap();
        assert_eq!(ok.plaintext.as_slice(), payload);

        let err = decrypt_vault_with_password(&envelope, "wrong-password", ENVELOPE_MAGIC);
        assert!(matches!(err, Err(LiteAuthError::WrongPassword)));
    }

    #[test]
    fn tampered_aad_or_ciphertext_fails_authentication() {
        let payload = br#"{"accounts":[]}"#;
        let kdf = KdfParams::fast_for_test();
        let (mut envelope, _key, _salt) =
            encrypt_vault_with_password(payload, "my-secret-pass", kdf).unwrap();

        // Tamper ciphertext byte
        let mut ct = BASE64.decode(envelope.ciphertext_b64.as_bytes()).unwrap();
        ct[0] ^= 0xff;
        envelope.ciphertext_b64 = BASE64.encode(&ct);

        let err = decrypt_vault_with_password(&envelope, "my-secret-pass", ENVELOPE_MAGIC);
        assert!(err.is_err());
    }

    #[test]
    fn backup_export_import_roundtrip() {
        let payload = br#"{"schema_version":1,"accounts":[]}"#;
        let kdf = KdfParams::fast_for_test();
        let backup = export_encrypted_backup(payload, "backup-pass-123", kdf).unwrap();
        let raw_str = String::from_utf8_lossy(&backup);
        assert!(!raw_str.contains("schema_version"));

        let restored = import_encrypted_backup(&backup, "backup-pass-123").unwrap();
        assert_eq!(restored.as_slice(), payload);

        assert!(matches!(
            import_encrypted_backup(&backup, "wrong-pass"),
            Err(LiteAuthError::WrongPassword)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn unix_key_file_protector_generates_unique_private_key_and_roundtrips() {
        use std::os::unix::fs::PermissionsExt;

        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let key_path_a = dir_a.path().join("keys").join(".device.key");
        let key_path_b = dir_b.path().join("keys").join(".device.key");

        let protector_a = UnixKeyFileProtector::new(key_path_a.clone());
        let dek = generate_random_key();
        let protected = protector_a.protect(&*dek).unwrap();

        // Key file and parent dir must exist with owner-only permissions (0600 / 0700)
        let file_mode = std::fs::metadata(&key_path_a).unwrap().permissions().mode() & 0o777;
        assert_eq!(file_mode, 0o600);
        let dir_mode = std::fs::metadata(key_path_a.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);

        // Fresh instance pointing at the same key file must decrypt identically
        let protector_a2 = UnixKeyFileProtector::new(key_path_a.clone());
        let recovered = protector_a2.unprotect(&protected).unwrap();
        assert_eq!(recovered.as_slice(), dek.as_slice());

        // unprotect() on a missing key path must fail WITHOUT creating a key file
        let protector_b = UnixKeyFileProtector::new(key_path_b.clone());
        assert!(protector_b.unprotect(&protected).is_err());
        assert!(!key_path_b.exists());

        // Separate directory must generate a distinct random key (never hardcoded)
        let _ = protector_b.protect(&*dek).unwrap();
        assert!(protector_b.unprotect(&protected).is_err());

        // Overly permissive key file (0644) must be rejected
        std::fs::set_permissions(&key_path_a, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(protector_a2.unprotect(&protected).is_err());
        std::fs::set_permissions(&key_path_a, std::fs::Permissions::from_mode(0o600)).unwrap();

        // Symlinked key file must be rejected
        let symlink_path = dir_a.path().join("keys").join(".symlink.key");
        std::os::unix::fs::symlink(&key_path_a, &symlink_path).unwrap();
        let protector_symlink = UnixKeyFileProtector::new(symlink_path);
        assert!(protector_symlink.unprotect(&protected).is_err());

        // Corrupted key file length must be rejected
        std::fs::write(&key_path_a, b"short-key").unwrap();
        let protector_corrupt = UnixKeyFileProtector::new(key_path_a);
        assert!(protector_corrupt.unprotect(&protected).is_err());
    }
}
