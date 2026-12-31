use std::sync::Arc;

use gpui::{App, ClipboardEntry, Task};
use liteauth_core::error::IpcError;
use liteauth_core::state::{AppState, ParsedAccountPreview};
use zeroize::Zeroizing;

pub(crate) fn recognize_clipboard(
    core: Arc<AppState>,
    cx: &App,
) -> Task<Result<Vec<ParsedAccountPreview>, IpcError>> {
    let native = cx.read_from_clipboard_async();
    cx.background_executor().spawn(async move {
        if let Ok(Some(item)) = native.await {
            for entry in item.into_entries() {
                match entry {
                    ClipboardEntry::Image(image) => {
                        let bytes = Zeroizing::new(image.bytes);
                        if let Ok(previews) = core.decode_qr_image_bytes(&bytes) {
                            return Ok(previews);
                        }
                    }
                    ClipboardEntry::String(text) => {
                        let text = Zeroizing::new(text.text);
                        if let Some(previews) = core.recognize_clipboard_text(&text)? {
                            return Ok(previews);
                        }
                    }
                    ClipboardEntry::ExternalPaths(_) => {}
                }
            }
        }
        core.recognize_clipboard_import()
    })
}
