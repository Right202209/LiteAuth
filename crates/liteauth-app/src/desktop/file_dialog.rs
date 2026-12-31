use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_BACKUP_FILE_BYTES: u64 = 64 * 1024 * 1024; // 64 MiB
pub const MAX_QR_FILE_BYTES: u64 = 20 * 1024 * 1024; // 20 MiB

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileDialogError {
    Unavailable(String),
    FileTooLarge { label: &'static str, max_mib: u64 },
    Io(String),
}

impl FileDialogError {
    pub fn user_message(&self) -> String {
        match self {
            Self::Unavailable(detail) => format!("无法打开系统文件选择器：{detail}"),
            Self::FileTooLarge { label, max_mib } => {
                format!("{label}超过 {max_mib} MiB 上限，请选择更小的文件")
            }
            Self::Io(detail) => detail.clone(),
        }
    }
}

/// Checks whether a native file-dialog backend is available before invoking `rfd`.
///
/// On Linux with `rfd`'s `xdg-portal` feature, `rfd` tries `org.freedesktop.portal.Desktop` over
/// D-Bus and falls back to `zenity`; if neither is available, `rfd` returns `None`, which is
/// otherwise indistinguishable from user cancellation. Probing first allows surfacing a clear error
/// instead of silently doing nothing.
#[cfg(target_os = "linux")]
fn ensure_file_dialog_backend() -> Result<(), FileDialogError> {
    if has_xdg_desktop_portal() || command_in_path("zenity") {
        Ok(())
    } else {
        Err(FileDialogError::Unavailable(
            "当前环境未检测到 xdg-desktop-portal 或 zenity".to_string(),
        ))
    }
}

#[cfg(not(target_os = "linux"))]
fn ensure_file_dialog_backend() -> Result<(), FileDialogError> {
    Ok(())
}

#[cfg(target_os = "linux")]
fn has_xdg_desktop_portal() -> bool {
    let has_session_bus = std::env::var_os("DBUS_SESSION_BUS_ADDRESS")
        .filter(|v| !v.is_empty())
        .is_some()
        || std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(|dir| PathBuf::from(dir).join("bus").exists())
            .unwrap_or(false);
    if !has_session_bus {
        return false;
    }

    // Inside Flatpak/Snap sandboxes, the host desktop portal is proxied over the session D-Bus
    // even though host `.service`/`.portal` files are not mounted inside the sandbox.
    if Path::new("/.flatpak-info").exists()
        || std::env::var_os("SNAP").filter(|v| !v.is_empty()).is_some()
    {
        return true;
    }

    let data_dirs = xdg_data_dirs();
    let has_service_file = data_dirs.iter().any(|base| {
        base.join("dbus-1/services/org.freedesktop.portal.Desktop.service")
            .exists()
    });
    if !has_service_file {
        return false;
    }

    // Verify a portal backend implementing `FileChooser` is installed.
    let mut portal_dirs: Vec<PathBuf> = Vec::new();
    if let Some(override_dir) = std::env::var_os("XDG_DESKTOP_PORTAL_DIR").filter(|v| !v.is_empty())
    {
        portal_dirs.push(PathBuf::from(override_dir));
    }
    for base in &data_dirs {
        portal_dirs.push(base.join("xdg-desktop-portal/portals"));
    }

    portal_dirs
        .iter()
        .any(|dir| dir_has_file_chooser_portal(dir))
}

#[cfg(target_os = "linux")]
fn xdg_data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home_data) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(home_data));
    } else if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(home).join(".local/share"));
    }

    if let Some(raw_dirs) = std::env::var_os("XDG_DATA_DIRS").filter(|v| !v.is_empty()) {
        for dir in std::env::split_paths(&raw_dirs) {
            if !dir.as_os_str().is_empty() {
                dirs.push(dir);
            }
        }
    } else {
        dirs.push(PathBuf::from("/usr/local/share"));
        dirs.push(PathBuf::from("/usr/share"));
    }
    dirs
}

#[cfg(target_os = "linux")]
fn dir_has_file_chooser_portal(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let path = entry.path();
            if path.extension().is_none_or(|ext| ext != "portal") {
                return false;
            }
            portal_file_supports_file_chooser(&path)
        })
}

#[cfg(target_os = "linux")]
fn portal_file_supports_file_chooser(path: &Path) -> bool {
    let Ok(content) = std::fs::read_to_string(path) else {
        return false;
    };
    content.lines().any(|line| {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("Interfaces=") else {
            return false;
        };
        rest.split(';')
            .any(|iface| iface.trim() == "org.freedesktop.impl.portal.FileChooser")
    })
}

#[cfg(target_os = "linux")]
fn command_in_path(bin: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| {
        let candidate = dir.join(bin);
        is_executable_file(&candidate)
    })
}

#[cfg(target_os = "linux")]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
        .unwrap_or(false)
}

/// Reads a regular file from disk while strictly capping memory allocation to `max_bytes`.
pub fn read_bounded_file(
    path: &Path,
    max_bytes: u64,
    label: &'static str,
) -> Result<Vec<u8>, FileDialogError> {
    let max_mib = max_bytes / (1024 * 1024);
    let path_metadata = std::fs::metadata(path)
        .map_err(|err| FileDialogError::Io(format!("读取{label}失败：{err}")))?;
    if !path_metadata.is_file() {
        return Err(FileDialogError::Io(format!("所选{label}不是普通文件")));
    }
    let file = std::fs::File::open(path)
        .map_err(|err| FileDialogError::Io(format!("读取{label}失败：{err}")))?;
    let meta = file
        .metadata()
        .map_err(|err| FileDialogError::Io(format!("读取{label}失败：{err}")))?;
    if !meta.is_file() {
        return Err(FileDialogError::Io(format!("所选{label}不是普通文件")));
    }
    if meta.len() > max_bytes {
        return Err(FileDialogError::FileTooLarge { label, max_mib });
    }
    let capacity = usize::try_from(meta.len()).unwrap_or(0);
    let mut bytes = Vec::with_capacity(capacity);
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|err| FileDialogError::Io(format!("读取{label}失败：{err}")))?;
    if bytes.len() as u64 > max_bytes {
        return Err(FileDialogError::FileTooLarge { label, max_mib });
    }
    Ok(bytes)
}

/// Offloads bounded file reading to a dedicated background thread so the GPUI UI thread never
/// stalls on slow or removable storage.
async fn read_bounded_file_async(
    path: PathBuf,
    max_bytes: u64,
    label: &'static str,
) -> Result<Vec<u8>, FileDialogError> {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::Builder::new()
        .name("liteauth-file-read".into())
        .spawn(move || {
            let _ = tx.send_blocking(read_bounded_file(&path, max_bytes, label));
        })
        .map_err(|err| FileDialogError::Io(format!("读取{label}失败：{err}")))?;
    rx.recv()
        .await
        .map_err(|_| FileDialogError::Io(format!("读取{label}失败：后台读取线程异常中断")))?
}

/// Opens a native file dialog to pick an encrypted `.liteauth` backup file and reads its bytes
/// after enforcing the 64 MiB size limit.
///
/// Returns:
/// - `Ok(Some((file_name, bytes)))` when a valid file was selected and read;
/// - `Ok(None)` when the user cancelled the dialog;
/// - `Err(FileDialogError)` when the dialog backend is unavailable, the file exceeds 64 MiB, or
///   reading fails.
pub async fn pick_backup_file_bytes() -> Result<Option<(String, Vec<u8>)>, FileDialogError> {
    ensure_file_dialog_backend()?;
    let Some(handle) = rfd::AsyncFileDialog::new()
        .set_title("选择 LiteAuth 加密备份文件")
        .add_filter("LiteAuth Backup", &["liteauth"])
        .pick_file()
        .await
    else {
        return Ok(None);
    };
    let file_name = handle.file_name();
    let path = handle.path().to_path_buf();
    let bytes = read_bounded_file_async(path, MAX_BACKUP_FILE_BYTES, "备份文件").await?;
    Ok(Some((file_name, bytes)))
}

/// Opens a native save dialog to write encrypted `.liteauth` backup bytes to disk.
///
/// Returns `Ok(None)` on user cancellation, `Ok(Some(path))` on success, or `Err(FileDialogError)`
/// if no dialog backend is available or writing fails.
pub async fn save_backup_file_bytes(
    default_filename: &str,
    bytes: Vec<u8>,
) -> Result<Option<PathBuf>, FileDialogError> {
    ensure_file_dialog_backend()?;
    let Some(handle) = rfd::AsyncFileDialog::new()
        .set_title("导出 LiteAuth 加密备份")
        .set_file_name(default_filename)
        .add_filter("LiteAuth Backup", &["liteauth"])
        .save_file()
        .await
    else {
        return Ok(None);
    };
    let path = handle.path().to_path_buf();
    handle
        .write(&bytes)
        .await
        .map_err(|err| FileDialogError::Io(format!("保存备份文件失败：{err}")))?;
    Ok(Some(path))
}

/// Opens a native file dialog to pick a QR image file (PNG/JPG/BMP/WebP) and reads its bytes
/// after enforcing the 20 MiB size limit.
pub async fn pick_qr_image_bytes() -> Result<Option<Vec<u8>>, FileDialogError> {
    ensure_file_dialog_backend()?;
    let Some(handle) = rfd::AsyncFileDialog::new()
        .set_title("选择包含 2FA 二维码的图片")
        .add_filter("Image", &["png", "jpg", "jpeg", "bmp", "webp"])
        .pick_file()
        .await
    else {
        return Ok(None);
    };
    let path = handle.path().to_path_buf();
    let bytes = read_bounded_file_async(path, MAX_QR_FILE_BYTES, "图片文件").await?;
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_bounded_file_rejects_oversized_with_clear_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("oversized.png");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(MAX_QR_FILE_BYTES + 1).unwrap();

        let err = read_bounded_file(&path, MAX_QR_FILE_BYTES, "图片文件").unwrap_err();
        assert_eq!(
            err,
            FileDialogError::FileTooLarge {
                label: "图片文件",
                max_mib: 20,
            }
        );
        assert!(err.user_message().contains("20 MiB"));
    }

    #[test]
    fn read_bounded_file_reads_valid_small_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ok.liteauth");
        std::fs::write(&path, b"hello").unwrap();

        let bytes = read_bounded_file(&path, MAX_BACKUP_FILE_BYTES, "备份文件").unwrap();
        assert_eq!(bytes, b"hello");
    }

    #[test]
    fn read_bounded_file_reports_missing_file_as_io_error() {
        let dir = tempfile::tempdir().unwrap();
        let err = read_bounded_file(
            &dir.path().join("missing.liteauth"),
            MAX_BACKUP_FILE_BYTES,
            "备份文件",
        )
        .unwrap_err();
        assert!(matches!(err, FileDialogError::Io(_)));
        assert!(err.user_message().contains("读取备份文件失败"));
    }

    #[test]
    fn read_bounded_file_rejects_directory_as_non_regular_file() {
        let dir = tempfile::tempdir().unwrap();
        let err = read_bounded_file(dir.path(), MAX_BACKUP_FILE_BYTES, "备份文件").unwrap_err();
        assert_eq!(
            err,
            FileDialogError::Io("所选备份文件不是普通文件".to_string())
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn portal_file_detection_requires_file_chooser_interface() {
        let dir = tempfile::tempdir().unwrap();
        let wlr = dir.path().join("wlr.portal");
        std::fs::write(
            &wlr,
            "[portal]\nDBusName=org.freedesktop.impl.portal.desktop.wlr\nInterfaces=org.freedesktop.impl.portal.Screenshot;org.freedesktop.impl.portal.ScreenCast;\n",
        )
        .unwrap();
        assert!(!dir_has_file_chooser_portal(dir.path()));

        let gtk = dir.path().join("gtk.portal");
        std::fs::write(
            &gtk,
            "[portal]\nDBusName=org.freedesktop.impl.portal.desktop.gtk\nInterfaces=org.freedesktop.impl.portal.FileChooser;org.freedesktop.impl.portal.Settings;\n",
        )
        .unwrap();
        assert!(dir_has_file_chooser_portal(dir.path()));
    }
}
