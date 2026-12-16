use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

/// All SVG and image icons bundled offline into the LiteAuth binary.
pub struct LiteAuthAssets;

pub const APP_ICON_32_PNG: &[u8] = include_bytes!("../assets/icons/32x32.png");

const ICONS: &[(&str, &[u8])] = &[
    (
        "icons/shield-key.svg",
        include_bytes!("../assets/icons/shield-key.svg"),
    ),
    ("icons/pin.svg", include_bytes!("../assets/icons/pin.svg")),
    (
        "icons/search.svg",
        include_bytes!("../assets/icons/search.svg"),
    ),
    (
        "icons/more-vert.svg",
        include_bytes!("../assets/icons/more-vert.svg"),
    ),
    ("icons/plus.svg", include_bytes!("../assets/icons/plus.svg")),
    (
        "icons/close.svg",
        include_bytes!("../assets/icons/close.svg"),
    ),
    (
        "icons/refresh.svg",
        include_bytes!("../assets/icons/refresh.svg"),
    ),
    ("icons/lock.svg", include_bytes!("../assets/icons/lock.svg")),
    ("icons/key.svg", include_bytes!("../assets/icons/key.svg")),
    ("icons/qr.svg", include_bytes!("../assets/icons/qr.svg")),
    ("icons/link.svg", include_bytes!("../assets/icons/link.svg")),
    ("icons/crop.svg", include_bytes!("../assets/icons/crop.svg")),
    (
        "icons/import.svg",
        include_bytes!("../assets/icons/import.svg"),
    ),
    (
        "icons/settings.svg",
        include_bytes!("../assets/icons/settings.svg"),
    ),
    (
        "icons/chevron-down.svg",
        include_bytes!("../assets/icons/chevron-down.svg"),
    ),
    (
        "icons/check.svg",
        include_bytes!("../assets/icons/check.svg"),
    ),
    ("icons/code.svg", include_bytes!("../assets/icons/code.svg")),
    ("icons/copy.svg", include_bytes!("../assets/icons/copy.svg")),
];

impl AssetSource for LiteAuthAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        for &(key, bytes) in ICONS {
            if key == path {
                return Ok(Some(Cow::Borrowed(bytes)));
            }
        }
        Ok(None)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|&&(key, _)| key.starts_with(path))
            .map(|&(key, _)| SharedString::from(key))
            .collect())
    }
}
