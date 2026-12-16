use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use directories::BaseDirs;
use zeroize::Zeroizing;

use crate::error::{LiteAuthError, Result};
use crate::vault::crypto::VaultEnvelope;
use crate::vault::model::{VaultData, CURRENT_SCHEMA_VERSION};

/// Resolved runtime storage paths for standard or portable mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub vault_path: PathBuf,
    pub prefs_path: PathBuf,
    pub portable_mode: bool,
}

/// Resolves application storage paths, automatically enabling Portable mode when either
/// `portable.flag` (file) or `data/` (directory) exists beside the executable.
pub fn resolve_app_paths(
    exe_dir: Option<&Path>,
    default_config_dir: Option<&Path>,
) -> Result<AppPaths> {
    if let Some(dir) = exe_dir {
        let portable_flag = dir.join("portable.flag");
        let portable_data = dir.join("data");
        if portable_flag.is_file() || portable_data.is_dir() {
            return Ok(AppPaths {
                vault_path: portable_data.join("vault.dat"),
                prefs_path: portable_data.join("prefs.json"),
                data_dir: portable_data,
                portable_mode: true,
            });
        }
    }

    let config_dir = default_config_dir
        .ok_or_else(|| LiteAuthError::IoError("Cannot determine application data dir".into()))?;
    let data_dir = config_dir.join("LiteAuth");
    Ok(AppPaths {
        vault_path: data_dir.join("vault.dat"),
        prefs_path: data_dir.join("prefs.json"),
        data_dir,
        portable_mode: false,
    })
}

/// Resolves default runtime paths using the running executable's directory and OS config directory.
pub fn detect_runtime_paths() -> Result<AppPaths> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let config_dir = BaseDirs::new().map(|b| b.config_dir().to_path_buf());
    resolve_app_paths(exe_dir.as_deref(), config_dir.as_deref())
}

/// Manages atomic persistence (`tmp -> fsync -> rename`) and verified `.bak` rollback.
#[derive(Debug, Clone)]
pub struct VaultStorage {
    vault_path: PathBuf,
    backup_path: PathBuf,
}

impl VaultStorage {
    pub fn new(vault_path: PathBuf) -> Self {
        let backup_path = backup_path_for(&vault_path);
        Self {
            vault_path,
            backup_path,
        }
    }

    /// Resolves `%APPDATA%\LiteAuth\vault.dat` (or portable `<exe_dir>\data\vault.dat`).
    pub fn default_path() -> Result<PathBuf> {
        Ok(detect_runtime_paths()?.vault_path)
    }

    pub fn vault_path(&self) -> &Path {
        &self.vault_path
    }

    pub fn backup_path(&self) -> &Path {
        &self.backup_path
    }

    pub fn exists(&self) -> bool {
        self.vault_path.exists() || self.backup_path.exists()
    }

    /// Reads the primary vault envelope, returning `(envelope, from_backup)`.
    /// Does NOT overwrite the primary file before cryptographic verification succeeds.
    pub fn load_envelope_with_source(&self) -> Result<Option<(VaultEnvelope, bool)>> {
        if !self.exists() {
            return Ok(None);
        }

        match self.read_envelope_file(&self.vault_path) {
            Ok(env) => Ok(Some((env, false))),
            Err(primary_err) => {
                if self.backup_path.exists() {
                    let backup_env = self.read_envelope_file(&self.backup_path)?;
                    Ok(Some((backup_env, true)))
                } else {
                    Err(primary_err)
                }
            }
        }
    }

    /// Reads the primary vault envelope, falling back to `.bak` if primary is missing or unreadable.
    pub fn load_envelope(&self) -> Result<Option<VaultEnvelope>> {
        Ok(self.load_envelope_with_source()?.map(|(env, _)| env))
    }

    /// Heals the primary vault file from a cryptographically verified backup envelope.
    pub fn heal_primary_from_verified_envelope(&self, envelope: &VaultEnvelope) -> Result<()> {
        self.save_envelope_without_rotating_backup(envelope)
    }

    /// Loads primary and backup candidate envelopes (`(envelope, from_backup)`) so decryption
    /// can fall back to `.bak` if primary ciphertext was tampered/corrupted on disk.
    pub fn load_envelope_candidates(&self) -> Result<Vec<(VaultEnvelope, bool)>> {
        let mut candidates = Vec::new();
        if self.vault_path.exists() {
            if let Ok(env) = self.read_envelope_file(&self.vault_path) {
                candidates.push((env, false));
            }
        }
        if self.backup_path.exists() {
            if let Ok(env) = self.read_envelope_file(&self.backup_path) {
                candidates.push((env, true));
            }
        }
        if candidates.is_empty() && self.exists() {
            return Err(LiteAuthError::VaultCorrupted);
        }
        Ok(candidates)
    }

    /// Atomically writes the encrypted envelope and synchronizes `.bak`:
    /// 1. Ensures parent directory exists
    /// 2. If a valid primary vault already exists and `.bak` is missing/corrupt, preserves it in `.bak`
    ///    before touching `vault.dat` (crash safety during primary replace)
    /// 3. Writes new envelope to same-directory temp file -> `sync_all()` -> atomic replace `vault.dat`
    /// 4. Atomically synchronizes `.bak` to the newly persisted verified generation so a subsequent
    ///    corruption of `vault.dat` does not silently lose the latest committed changes (e.g. batch imports)
    pub fn save_envelope(&self, envelope: &VaultEnvelope) -> Result<()> {
        self.ensure_parent_dir()?;

        // Ensure `.bak` holds a valid previous generation before replacing primary.
        if self.vault_path.exists()
            && self.read_envelope_file(&self.vault_path).is_ok()
            && self.read_envelope_file(&self.backup_path).is_err()
        {
            let existing_bytes = fs::read(&self.vault_path).map_err(|e| {
                LiteAuthError::IoError(format!("Failed reading current vault: {e}"))
            })?;
            atomic_write_bytes(&self.backup_path, &existing_bytes)?;
        }

        let serialized =
            serde_json::to_vec_pretty(envelope).map_err(|_| LiteAuthError::CryptoError)?;
        atomic_write_bytes(&self.vault_path, &serialized)?;
        atomic_write_bytes(&self.backup_path, &serialized)?;
        Ok(())
    }

    /// Moves corrupted `vault.dat` / `vault.dat.bak` files aside with a `.corrupted.<suffix>`
    /// extension before resetting or recovering the vault, preserving evidence for offline recovery.
    pub fn archive_corrupted_files(&self, suffix: &str) -> Result<()> {
        for path in [&self.vault_path, &self.backup_path] {
            if path.exists() {
                let mut archived = path.as_os_str().to_os_string();
                archived.push(format!(".corrupted.{suffix}"));
                let archived_path = PathBuf::from(archived);
                fs::rename(path, &archived_path).map_err(|e| {
                    LiteAuthError::IoError(format!("Failed archiving corrupted vault file: {e}"))
                })?;
            }
        }
        Ok(())
    }

    /// Atomically writes both `.bak` and primary vault with the same new envelope.
    /// Writes `.bak` FIRST so a failure mid-transition can never leave an older DPAPI
    /// or old-password `.bak` alongside a newly encrypted primary vault.
    pub fn save_envelope_and_sync_backup(&self, envelope: &VaultEnvelope) -> Result<()> {
        self.ensure_parent_dir()?;
        let serialized =
            serde_json::to_vec_pretty(envelope).map_err(|_| LiteAuthError::CryptoError)?;
        atomic_write_bytes(&self.backup_path, &serialized)?;
        atomic_write_bytes(&self.vault_path, &serialized)?;
        Ok(())
    }

    fn save_envelope_without_rotating_backup(&self, envelope: &VaultEnvelope) -> Result<()> {
        self.ensure_parent_dir()?;
        let serialized =
            serde_json::to_vec_pretty(envelope).map_err(|_| LiteAuthError::CryptoError)?;
        atomic_write_bytes(&self.vault_path, &serialized)
    }

    fn ensure_parent_dir(&self) -> Result<()> {
        if let Some(parent) = self.vault_path.parent() {
            if parent.as_os_str().is_empty() {
                return Ok(());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(parent)
                    .map_err(|e| {
                        LiteAuthError::IoError(format!("Failed creating vault directory: {e}"))
                    })?;
            }
            #[cfg(not(unix))]
            {
                fs::create_dir_all(parent).map_err(|e| {
                    LiteAuthError::IoError(format!("Failed creating vault directory: {e}"))
                })?;
            }
        }
        Ok(())
    }

    fn read_envelope_file(&self, path: &Path) -> Result<VaultEnvelope> {
        let bytes = fs::read(path)
            .map_err(|e| LiteAuthError::IoError(format!("Failed reading vault file: {e}")))?;
        serde_json::from_slice(&bytes).map_err(|_| LiteAuthError::VaultCorrupted)
    }
}

#[derive(serde::Deserialize)]
struct SchemaVersionProbe {
    #[serde(default)]
    schema_version: u32,
}

/// Parses and migrates decrypted vault JSON bytes into the current `VaultData` schema.
/// Uses direct deserialization into `VaultData` (whose secrets are `ZeroizeOnDrop`) for the
/// current schema version so no extra unzeroized `serde_json::Value` tree is allocated.
pub fn parse_and_migrate_vault(plaintext: &[u8]) -> Result<VaultData> {
    let probe: SchemaVersionProbe =
        serde_json::from_slice(plaintext).map_err(|_| LiteAuthError::VaultCorrupted)?;

    if probe.schema_version > CURRENT_SCHEMA_VERSION {
        return Err(LiteAuthError::UnsupportedSchemaVersion(
            probe.schema_version,
        ));
    }

    if probe.schema_version == CURRENT_SCHEMA_VERSION {
        return serde_json::from_slice::<VaultData>(plaintext)
            .map_err(|_| LiteAuthError::VaultCorrupted);
    }

    // Legacy v0 -> v1 forward migration (missing settings defaults via `#[serde(default)]`)
    let mut data: VaultData =
        serde_json::from_slice(plaintext).map_err(|_| LiteAuthError::VaultCorrupted)?;
    data.schema_version = CURRENT_SCHEMA_VERSION;
    Ok(data)
}

pub fn serialize_vault_data(data: &VaultData) -> Result<Zeroizing<Vec<u8>>> {
    let bytes = serde_json::to_vec(data).map_err(|_| LiteAuthError::CryptoError)?;
    Ok(Zeroizing::new(bytes))
}

fn backup_path_for(vault_path: &Path) -> PathBuf {
    let mut os = vault_path.as_os_str().to_os_string();
    os.push(".bak");
    PathBuf::from(os)
}

pub(crate) fn atomic_write_bytes(target: &Path, data: &[u8]) -> Result<()> {
    let parent = target
        .parent()
        .ok_or_else(|| LiteAuthError::IoError("Invalid target path".into()))?;
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("vault.dat");
    let tmp_name = format!(".{file_name}.{}.tmp", uuid::Uuid::new_v4());
    let tmp_path = parent.join(tmp_name);

    {
        let mut opts = OpenOptions::new();
        opts.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts
            .open(&tmp_path)
            .map_err(|e| LiteAuthError::IoError(format!("Failed creating temp file: {e}")))?;

        if let Err(e) = file.write_all(data).and_then(|()| file.sync_all()) {
            let _ = fs::remove_file(&tmp_path);
            return Err(LiteAuthError::IoError(format!(
                "Failed writing/syncing temp file: {e}"
            )));
        }
    }

    if let Err(e) = replace_file(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(LiteAuthError::IoError(format!(
            "Failed atomically replacing vault file: {e}"
        )));
    }

    // Best-effort directory sync on Unix
    #[cfg(unix)]
    if let Ok(dir) = File::open(parent) {
        let _ = dir.sync_all();
    }

    Ok(())
}

fn replace_file(tmp_path: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };

        let src: Vec<u16> = tmp_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let dst: Vec<u16> = target
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        // SAFETY: `src` and `dst` are valid NUL-terminated UTF-16 paths alive for the call.
        let ok = unsafe {
            MoveFileExW(
                src.as_ptr(),
                dst.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
    #[cfg(not(windows))]
    {
        fs::rename(tmp_path, target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::crypto::{default_key_protector, encrypt_vault_dpapi, generate_random_key};

    #[test]
    fn atomic_write_syncs_backup_to_latest_and_recovers_on_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let storage = VaultStorage::new(dir.path().join("vault.dat"));
        let protector = default_key_protector();
        let dek = generate_random_key();

        let env1 = encrypt_vault_dpapi(b"version-1", &dek, protector.as_ref()).unwrap();
        storage.save_envelope(&env1).unwrap();
        assert!(storage.vault_path().exists());
        assert!(storage.backup_path().exists());

        let env2 = encrypt_vault_dpapi(b"version-2", &dek, protector.as_ref()).unwrap();
        storage.save_envelope(&env2).unwrap();
        assert!(storage.backup_path().exists());

        // Corrupt the primary file with garbage
        fs::write(storage.vault_path(), b"{corrupted-truncated-json").unwrap();

        // Loading recovers the latest synced `.bak` (env2) and marks `from_backup = true`
        let (recovered, from_backup) = storage.load_envelope_with_source().unwrap().unwrap();
        assert!(from_backup);
        assert_eq!(recovered.ciphertext_b64, env2.ciphertext_b64);

        // Ensure no stray .tmp files were left behind
        let tmp_count = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(tmp_count, 0);
    }

    #[test]
    fn archive_corrupted_files_preserves_both_primary_and_backup() {
        let dir = tempfile::tempdir().unwrap();
        let storage = VaultStorage::new(dir.path().join("vault.dat"));
        fs::write(storage.vault_path(), b"bad-primary").unwrap();
        fs::write(storage.backup_path(), b"bad-backup").unwrap();

        storage.archive_corrupted_files("12345").unwrap();
        assert!(!storage.vault_path().exists());
        assert!(!storage.backup_path().exists());
        assert_eq!(
            fs::read(dir.path().join("vault.dat.corrupted.12345")).unwrap(),
            b"bad-primary"
        );
        assert_eq!(
            fs::read(dir.path().join("vault.dat.bak.corrupted.12345")).unwrap(),
            b"bad-backup"
        );
    }

    #[test]
    fn schema_migration_v0_to_v1_and_future_version_rejected() {
        let legacy_json = br#"{"schema_version":0,"accounts":[]}"#;
        let migrated = parse_and_migrate_vault(legacy_json).unwrap();
        assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(migrated.accounts.is_empty());

        let future_json = br#"{"schema_version":999,"accounts":[]}"#;
        assert!(matches!(
            parse_and_migrate_vault(future_json),
            Err(LiteAuthError::UnsupportedSchemaVersion(999))
        ));
    }

    #[test]
    fn portable_mode_detected_from_flag_or_data_directory() {
        let exe_dir = tempfile::tempdir().unwrap();
        let cfg_dir = tempfile::tempdir().unwrap();

        // Standard mode by default
        let standard = resolve_app_paths(Some(exe_dir.path()), Some(cfg_dir.path())).unwrap();
        assert!(!standard.portable_mode);
        assert_eq!(
            standard.vault_path,
            cfg_dir.path().join("LiteAuth").join("vault.dat")
        );

        // portable.flag enables portable mode
        fs::write(exe_dir.path().join("portable.flag"), b"").unwrap();
        let by_flag = resolve_app_paths(Some(exe_dir.path()), Some(cfg_dir.path())).unwrap();
        assert!(by_flag.portable_mode);
        assert_eq!(
            by_flag.vault_path,
            exe_dir.path().join("data").join("vault.dat")
        );
        assert_eq!(
            by_flag.prefs_path,
            exe_dir.path().join("data").join("prefs.json")
        );

        // Remove flag and create `data/` dir -> still portable mode
        fs::remove_file(exe_dir.path().join("portable.flag")).unwrap();
        fs::create_dir(exe_dir.path().join("data")).unwrap();
        let by_dir = resolve_app_paths(Some(exe_dir.path()), Some(cfg_dir.path())).unwrap();
        assert!(by_dir.portable_mode);
        assert_eq!(by_dir.data_dir, exe_dir.path().join("data"));
    }

    #[cfg(unix)]
    #[test]
    fn unix_atomic_write_enforces_owner_only_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let storage = VaultStorage::new(dir.path().join("vault.dat"));
        let protector = default_key_protector();
        let dek = generate_random_key();
        let env1 = encrypt_vault_dpapi(br#"{"v":1}"#, &dek, protector.as_ref()).unwrap();
        let env2 = encrypt_vault_dpapi(br#"{"v":2}"#, &dek, protector.as_ref()).unwrap();

        storage.save_envelope(&env1).unwrap();
        storage.save_envelope(&env2).unwrap();

        let vault_mode = fs::metadata(storage.vault_path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        let backup_mode = fs::metadata(storage.backup_path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(vault_mode, 0o600);
        assert_eq!(backup_mode, 0o600);
    }
}
