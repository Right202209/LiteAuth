use data_encoding::BASE64;
use image::{DynamicImage, GrayImage, ImageFormat, RgbaImage};
use qrcode::render::svg;
use qrcode::QrCode;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::error::{LiteAuthError, Result};
use crate::otp::migration::parse_migration_uri;
use crate::otp::uri::{parse_otpauth_uri, ParsedOtpAccount};

const MAX_QR_IMAGE_BYTES: usize = 20 * 1024 * 1024; // 20 MiB
const MAX_QR_IMAGE_DIM: u32 = 8_192;
const MAX_QR_DECODE_ALLOC: u64 = 64 * 1024 * 1024; // 64 MiB

fn bounded_image_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_QR_IMAGE_DIM);
    limits.max_image_height = Some(MAX_QR_IMAGE_DIM);
    limits.max_alloc = Some(MAX_QR_DECODE_ALLOC);
    limits
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScreenRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScreenCapturePreview {
    pub width: u32,
    pub height: u32,
    pub png_base64: String,
}

/// Generates an SVG QR code string for a single `otpauth://` URI.
pub fn generate_qr_svg(content: &str) -> Result<String> {
    let code = QrCode::new(content.as_bytes())
        .map_err(|e| LiteAuthError::QrEncodeFailed(e.to_string()))?;
    let svg_str = code
        .render::<svg::Color<'_>>()
        .min_dimensions(200, 200)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#FFFFFF"))
        .quiet_zone(true)
        .build();
    Ok(svg_str)
}

/// Generates a square boolean module matrix (`true` = dark module) for native canvas QR rendering.
pub fn generate_qr_matrix(content: &str) -> Result<(usize, Vec<bool>)> {
    let code = QrCode::new(content.as_bytes())
        .map_err(|e| LiteAuthError::QrEncodeFailed(e.to_string()))?;
    let width = code.width();
    let colors = code.to_colors();
    let modules = colors
        .into_iter()
        .map(|c| matches!(c, qrcode::Color::Dark))
        .collect();
    Ok((width, modules))
}

/// Decodes all QR payloads found in an encoded image buffer (PNG/JPEG/BMP/WebP).
pub fn decode_qr_from_image_bytes(bytes: &[u8]) -> Result<Vec<String>> {
    if bytes.is_empty() || bytes.len() > MAX_QR_IMAGE_BYTES {
        return Err(LiteAuthError::QrDecodeFailed(
            "Image size is empty or exceeds 20 MiB limit".into(),
        ));
    }

    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| LiteAuthError::QrDecodeFailed("Unsupported or invalid image format".into()))?;
    reader.limits(bounded_image_limits());
    let img = reader
        .decode()
        .map_err(|_| LiteAuthError::QrDecodeFailed("Unsupported or invalid image format".into()))?;
    decode_dynamic_image_and_clear(img)
}

/// Decodes QR payloads from raw RGBA8 pixels (e.g., clipboard image or screen capture).
pub fn decode_qr_from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Vec<String>> {
    let mut rgba = Zeroizing::new(rgba);
    if width == 0 || height == 0 || width > MAX_QR_IMAGE_DIM || height > MAX_QR_IMAGE_DIM {
        return Err(LiteAuthError::QrDecodeFailed(
            "RGBA image dimensions out of bounds".into(),
        ));
    }
    let expected_len = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|pixels| pixels.checked_mul(4))
        .filter(|bytes| *bytes <= MAX_QR_DECODE_ALLOC)
        .ok_or_else(|| {
            LiteAuthError::QrDecodeFailed("Clipboard image exceeds memory limit".into())
        })?;
    if rgba.len() as u64 != expected_len {
        return Err(LiteAuthError::QrDecodeFailed(
            "Clipboard image dimensions are invalid".into(),
        ));
    }
    let img = RgbaImage::from_raw(width, height, std::mem::take(&mut *rgba))
        .ok_or_else(|| LiteAuthError::QrDecodeFailed("Invalid RGBA image dimensions".into()))?;
    decode_dynamic_image_and_clear(DynamicImage::ImageRgba8(img))
}

/// Crops a region from a PNG image buffer and decodes any QR codes inside it.
pub fn decode_qr_from_cropped_png(png_bytes: &[u8], region: &ScreenRegion) -> Result<Vec<String>> {
    if region.width < 16 || region.height < 16 {
        return Err(LiteAuthError::QrDecodeFailed(
            "Selected region is too small".into(),
        ));
    }
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(png_bytes), ImageFormat::Png);
    reader.limits(bounded_image_limits());
    let img = reader
        .decode()
        .map_err(|_| LiteAuthError::QrDecodeFailed("Invalid capture PNG".into()))?;
    let max_w = img.width().saturating_sub(region.x);
    let max_h = img.height().saturating_sub(region.y);
    let crop_w = region.width.min(max_w);
    let crop_h = region.height.min(max_h);
    if crop_w < 16 || crop_h < 16 {
        return Err(LiteAuthError::QrDecodeFailed(
            "Selected region is outside screen bounds".into(),
        ));
    }
    let cropped = img.crop_imm(region.x, region.y, crop_w, crop_h);
    let result = decode_dynamic_image_and_clear(cropped);
    let mut capture_bytes = img.into_bytes();
    capture_bytes.zeroize();
    result
}

/// Parses one or more decoded QR payloads (`otpauth://` or `otpauth-migration://`) into accounts.
pub fn parse_qr_payloads_to_accounts(payloads: &[String]) -> Result<Vec<ParsedOtpAccount>> {
    let mut accounts = Vec::new();
    for payload in payloads {
        let trimmed = payload.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("otpauth://") {
            accounts.push(parse_otpauth_uri(trimmed)?);
        } else if lower.starts_with("otpauth-migration://") {
            accounts.extend(parse_migration_uri(trimmed)?);
        }
    }
    if accounts.is_empty() {
        return Err(LiteAuthError::QrDecodeFailed(
            "No valid otpauth:// or otpauth-migration:// QR code found".into(),
        ));
    }
    Ok(accounts)
}

fn decode_qr_from_dynamic_image(img: &DynamicImage) -> Result<Vec<String>> {
    let gray = SensitiveGrayImage(img.to_luma8());
    let mut payloads = decode_qr_candidate(&gray.0);
    if payloads.is_empty() && gray.0.width().max(gray.0.height()) <= 2_048 {
        let enlarged = SensitiveGrayImage(image::imageops::resize(
            &gray.0,
            gray.0.width().saturating_mul(2).min(MAX_QR_IMAGE_DIM),
            gray.0.height().saturating_mul(2).min(MAX_QR_IMAGE_DIM),
            image::imageops::FilterType::Nearest,
        ));
        payloads = decode_qr_candidate(&enlarged.0);
    }
    if payloads.is_empty() {
        let rotated = SensitiveGrayImage(image::imageops::rotate90(&gray.0));
        payloads = decode_qr_candidate(&rotated.0);
    }
    if payloads.is_empty() {
        let rotated = SensitiveGrayImage(image::imageops::rotate180(&gray.0));
        payloads = decode_qr_candidate(&rotated.0);
    }
    if payloads.is_empty() {
        let rotated = SensitiveGrayImage(image::imageops::rotate270(&gray.0));
        payloads = decode_qr_candidate(&rotated.0);
    }
    if payloads.is_empty() {
        let mut inverted = SensitiveGrayImage(gray.0.clone());
        image::imageops::invert(&mut inverted.0);
        payloads = decode_qr_candidate(&inverted.0);
    }

    if payloads.is_empty() {
        return Err(LiteAuthError::QrDecodeFailed(
            "No QR code detected in image".into(),
        ));
    }
    Ok(payloads)
}

fn decode_dynamic_image_and_clear(img: DynamicImage) -> Result<Vec<String>> {
    let result = decode_qr_from_dynamic_image(&img);
    let mut decoded_bytes = img.into_bytes();
    decoded_bytes.zeroize();
    result
}

struct SensitiveGrayImage(GrayImage);

impl Drop for SensitiveGrayImage {
    fn drop(&mut self) {
        self.0.as_flat_samples_mut().samples.zeroize();
    }
}

fn decode_qr_candidate(gray: &GrayImage) -> Vec<String> {
    let mut prepared = rqrr::PreparedImage::prepare(gray.clone());
    let grids = prepared.detect_grids();
    let mut payloads = Vec::new();
    for grid in grids {
        if let Ok((_meta, content)) = grid.decode() {
            if !content.is_empty() && !payloads.contains(&content) {
                payloads.push(content);
            }
        }
    }
    payloads
}

/// Encodes an RGBA image into a PNG byte buffer.
pub fn encode_rgba_to_png(width: u32, height: u32, rgba: Vec<u8>) -> Result<Vec<u8>> {
    let img = RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| LiteAuthError::SystemError("Invalid screen capture buffer".into()))?;
    let mut out = std::io::Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| LiteAuthError::SystemError(format!("PNG encode failed: {e}")))?;
    Ok(out.into_inner())
}

/// Captures the full Windows virtual desktop into raw PNG bytes without intermediate Base64 encoding.
/// Uses checked allocation math, validates `SelectObject`, RAII GDI guards, and `Zeroizing` pixel buffers.
#[cfg(windows)]
pub fn capture_virtual_screen_raw_png() -> Result<(u32, u32, Zeroizing<Vec<u8>>)> {
    use std::mem::size_of;
    use windows_sys::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        HDC, HGDIOBJ, HGDI_ERROR, SRCCOPY,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };

    const MAX_CAPTURE_DIM: i32 = 16_384;
    const MAX_CAPTURE_BYTES: usize = 256 * 1024 * 1024;

    struct ScreenDcGuard(HDC);
    impl Drop for ScreenDcGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    ReleaseDC(std::ptr::null_mut(), self.0);
                }
            }
        }
    }

    struct MemDcGuard(HDC);
    impl Drop for MemDcGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DeleteDC(self.0);
                }
            }
        }
    }

    struct BitmapGuard(HGDIOBJ);
    impl Drop for BitmapGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DeleteObject(self.0);
                }
            }
        }
    }

    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if vw <= 0 || vh <= 0 || vw > MAX_CAPTURE_DIM || vh > MAX_CAPTURE_DIM {
            return Err(LiteAuthError::SystemError(
                "Unable to determine safe screen dimensions".into(),
            ));
        }

        let buf_len = (vw as usize)
            .checked_mul(vh as usize)
            .and_then(|px_cnt| px_cnt.checked_mul(4))
            .filter(|&len| len <= MAX_CAPTURE_BYTES)
            .ok_or_else(|| {
                LiteAuthError::SystemError("Virtual screen buffer size exceeds safe limit".into())
            })?;

        let hdc_screen = ScreenDcGuard(GetDC(std::ptr::null_mut()));
        if hdc_screen.0.is_null() {
            return Err(LiteAuthError::SystemError("Failed to get screen DC".into()));
        }

        let hdc_mem = MemDcGuard(CreateCompatibleDC(hdc_screen.0));
        if hdc_mem.0.is_null() {
            return Err(LiteAuthError::SystemError(
                "Failed to create compatible DC".into(),
            ));
        }

        let hbm = BitmapGuard(CreateCompatibleBitmap(hdc_screen.0, vw, vh) as HGDIOBJ);
        if hbm.0.is_null() {
            return Err(LiteAuthError::SystemError(
                "Failed to create compatible bitmap".into(),
            ));
        }

        let old_obj = SelectObject(hdc_mem.0, hbm.0);
        if old_obj.is_null() || old_obj == HGDI_ERROR {
            return Err(LiteAuthError::SystemError(
                "Failed to select screen capture bitmap into DC".into(),
            ));
        }

        let blt_ok = BitBlt(hdc_mem.0, 0, 0, vw, vh, hdc_screen.0, vx, vy, SRCCOPY);
        // Deselect `hbm` from `hdc_mem` BEFORE calling `GetDIBits` per Win32 GDI contract.
        SelectObject(hdc_mem.0, old_obj);

        if blt_ok == 0 {
            return Err(LiteAuthError::SystemError(
                "Screen capture BitBlt failed".into(),
            ));
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: vw,
                biHeight: -vh, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [std::mem::zeroed(); 1],
        };

        let mut bgra = Zeroizing::new(vec![0u8; buf_len]);
        let lines = GetDIBits(
            hdc_mem.0,
            hbm.0 as _,
            0,
            vh as u32,
            bgra.as_mut_ptr() as *mut _,
            &mut bmi,
            DIB_RGB_COLORS,
        );
        if lines == 0 {
            return Err(LiteAuthError::SystemError(
                "Screen capture GetDIBits failed".into(),
            ));
        }

        // Convert BGRA -> RGBA in place
        for px in bgra.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            px[3] = 255;
        }

        let mut rgba_owned = std::mem::take(&mut *bgra);
        let png_res = encode_rgba_to_png(vw as u32, vh as u32, rgba_owned.clone());
        zeroize::Zeroize::zeroize(&mut rgba_owned);
        let png_bytes = Zeroizing::new(png_res?);
        Ok((vw as u32, vh as u32, png_bytes))
    }
}

#[cfg(not(windows))]
pub fn capture_virtual_screen_raw_png() -> Result<(u32, u32, Zeroizing<Vec<u8>>)> {
    Err(LiteAuthError::SystemError(
        "Screen capture is only supported on Windows".into(),
    ))
}

/// Captures the full Windows virtual desktop into a PNG preview for screen-region QR snipping.
pub fn capture_virtual_screen_png() -> Result<(ScreenCapturePreview, Vec<u8>)> {
    let (width, height, png_bytes) = capture_virtual_screen_raw_png()?;
    let preview = ScreenCapturePreview {
        width,
        height,
        png_base64: BASE64.encode(&png_bytes),
    };
    Ok((preview, (*png_bytes).clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    fn render_qr_png(content: &str) -> Vec<u8> {
        let code = QrCode::new(content.as_bytes()).unwrap();
        let img = code.render::<Luma<u8>>().min_dimensions(240, 240).build();
        let mut cursor = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageLuma8(img)
            .write_to(&mut cursor, ImageFormat::Png)
            .unwrap();
        cursor.into_inner()
    }

    #[test]
    fn qr_encode_and_decode_roundtrip_for_otpauth_uri() {
        let uri = "otpauth://totp/GitHub:alice%40example.com?secret=JBSWY3DPEHPK3PXP&issuer=GitHub";
        let svg = generate_qr_svg(uri).unwrap();
        assert!(svg.contains("<svg"));

        let (width, modules) = generate_qr_matrix(uri).unwrap();
        assert!(width >= 21);
        assert_eq!(modules.len(), width * width);
        assert!(modules.iter().any(|&dark| dark));

        let png = render_qr_png(uri);
        let decoded = decode_qr_from_image_bytes(&png).unwrap();
        assert_eq!(decoded, vec![uri.to_string()]);

        let accounts = parse_qr_payloads_to_accounts(&decoded).unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].issuer, "GitHub");
        assert_eq!(accounts[0].name, "alice@example.com");
        assert_eq!(accounts[0].secret.as_str(), "JBSWY3DPEHPK3PXP");
    }

    #[test]
    fn decode_cropped_region_from_larger_screen_png() {
        let uri = "otpauth://totp/AWS:prod?secret=JBSWY3DPEHPK3PXP&issuer=AWS";
        let qr_png = render_qr_png(uri);
        let qr_img = image::load_from_memory(&qr_png).unwrap().to_rgba8();

        // Place the QR inside a larger white canvas at (80, 60)
        let mut canvas = RgbaImage::from_pixel(500, 400, image::Rgba([255, 255, 255, 255]));
        image::imageops::overlay(&mut canvas, &qr_img, 80, 60);
        let canvas_png = encode_rgba_to_png(500, 400, canvas.into_raw()).unwrap();

        let region = ScreenRegion {
            x: 70,
            y: 50,
            width: qr_img.width() + 20,
            height: qr_img.height() + 20,
        };
        let decoded = decode_qr_from_cropped_png(&canvas_png, &region).unwrap();
        assert_eq!(decoded, vec![uri.to_string()]);
    }

    #[test]
    fn reject_invalid_image_or_non_otp_qr() {
        assert!(decode_qr_from_image_bytes(b"not-an-image").is_err());
        let plain_qr = render_qr_png("https://example.com");
        let payloads = decode_qr_from_image_bytes(&plain_qr).unwrap();
        assert!(parse_qr_payloads_to_accounts(&payloads).is_err());
    }

    #[test]
    fn qr_decoder_recovers_rotated_inverted_and_small_screenshot_codes() {
        let uri = "otpauth://totp/GitHub:alice?secret=JBSWY3DPEHPK3PXP&issuer=GitHub";
        let source = image::load_from_memory(&render_qr_png(uri))
            .unwrap()
            .to_luma8();
        let rotated = image::imageops::rotate90(&source);
        let mut inverted = rotated.clone();
        image::imageops::invert(&mut inverted);
        let small =
            image::imageops::resize(&inverted, 96, 96, image::imageops::FilterType::Nearest);
        let mut cursor = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageLuma8(small)
            .write_to(&mut cursor, ImageFormat::Png)
            .unwrap();

        let decoded = decode_qr_from_image_bytes(&cursor.into_inner()).unwrap();
        assert!(decoded.iter().any(|payload| payload == uri));
    }
}
