use std::path::PathBuf;

const MAX_BACKUP_FILE_BYTES: u64 = 64 * 1024 * 1024; // 64 MiB
const MAX_QR_FILE_BYTES: u64 = 20 * 1024 * 1024; // 20 MiB

/// Opens a native file dialog to pick an encrypted `.liteauth` backup file and reads its bytes
/// after enforcing the 64 MiB size limit.
pub async fn pick_backup_file_bytes() -> Option<(String, Vec<u8>)> {
    let handle = rfd::AsyncFileDialog::new()
        .set_title("选择 LiteAuth 加密备份文件")
        .add_filter("LiteAuth Backup", &["liteauth"])
        .pick_file()
        .await?;
    if let Ok(meta) = std::fs::metadata(handle.path()) {
        if meta.len() > MAX_BACKUP_FILE_BYTES {
            return None;
        }
    }
    let file_name = handle.file_name();
    let bytes = handle.read().await;
    if bytes.len() as u64 > MAX_BACKUP_FILE_BYTES {
        return None;
    }
    Some((file_name, bytes))
}

/// Opens a native save dialog to write encrypted `.liteauth` backup bytes to disk.
pub async fn save_backup_file_bytes(
    default_filename: &str,
    bytes: Vec<u8>,
) -> std::io::Result<Option<PathBuf>> {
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
    handle.write(&bytes).await?;
    Ok(Some(path))
}

/// Opens a native file dialog to pick a QR image file (PNG/JPG/BMP/WebP) and reads its bytes
/// after enforcing the 20 MiB size limit.
pub async fn pick_qr_image_bytes() -> Option<Vec<u8>> {
    let handle = rfd::AsyncFileDialog::new()
        .set_title("选择包含 2FA 二维码的图片")
        .add_filter("Image", &["png", "jpg", "jpeg", "bmp", "webp"])
        .pick_file()
        .await?;
    if let Ok(meta) = std::fs::metadata(handle.path()) {
        if meta.len() > MAX_QR_FILE_BYTES {
            return None;
        }
    }
    let bytes = handle.read().await;
    if bytes.len() as u64 > MAX_QR_FILE_BYTES {
        return None;
    }
    Some(bytes)
}
