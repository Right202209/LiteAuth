use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use crate::error::{LiteAuthError, Result};

/// Platform-abstracted clipboard backend (Win32 via `arboard` on Windows; mockable in tests).
pub trait ClipboardBackend: Send + Sync {
    fn get_text(&self) -> Result<Option<String>>;
    fn set_text(&self, text: &str) -> Result<()>;
    fn set_plain_text(&self, text: &str) -> Result<()> {
        self.set_text(text)
    }
    fn clear(&self) -> Result<()>;
    fn get_image_rgba(&self) -> Result<Option<(u32, u32, Vec<u8>)>>;
}

#[cfg(any(windows, feature = "system-clipboard"))]
pub struct SystemClipboardBackend {
    /// Kept alive across calls so Linux/X11 selection ownership is retained until cleared or exit.
    clipboard: Mutex<Option<arboard::Clipboard>>,
}

#[cfg(any(windows, feature = "system-clipboard"))]
impl SystemClipboardBackend {
    pub fn new() -> Self {
        Self {
            clipboard: Mutex::new(None),
        }
    }

    fn with_clipboard<T, F>(&self, op: F) -> Result<T>
    where
        F: FnOnce(&mut arboard::Clipboard) -> Result<T>,
    {
        let mut guard = self
            .clipboard
            .lock()
            .map_err(|_| LiteAuthError::SystemError("Clipboard lock poisoned".into()))?;
        if guard.is_none() {
            let cb = arboard::Clipboard::new()
                .map_err(|e| LiteAuthError::SystemError(format!("Clipboard open failed: {e}")))?;
            *guard = Some(cb);
        }
        let cb = guard
            .as_mut()
            .ok_or_else(|| LiteAuthError::SystemError("Clipboard unavailable".into()))?;
        op(cb)
    }
}

#[cfg(any(windows, feature = "system-clipboard"))]
impl Default for SystemClipboardBackend {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(any(windows, feature = "system-clipboard"))]
impl ClipboardBackend for SystemClipboardBackend {
    fn get_text(&self) -> Result<Option<String>> {
        self.with_clipboard(|cb| match cb.get_text() {
            Ok(text) => Ok(Some(text)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(e) => Err(LiteAuthError::SystemError(format!(
                "Clipboard read failed: {e}"
            ))),
        })
    }

    fn set_text(&self, text: &str) -> Result<()> {
        self.with_clipboard(|cb| {
            #[cfg(windows)]
            {
                use arboard::SetExtWindows;
                // Exclude sensitive OTP codes from Windows Clipboard History (Win+V) and Cloud Clipboard Sync.
                cb.set()
                    .exclude_from_history()
                    .exclude_from_cloud()
                    .text(text.to_string())
                    .map_err(|e| LiteAuthError::SystemError(format!("Clipboard write failed: {e}")))
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                use arboard::SetExtLinux;
                // Mark OTP copy with `x-kde-passwordManagerHint=secret` so Linux clipboard managers skip history.
                cb.set()
                    .exclude_from_history()
                    .text(text.to_string())
                    .map_err(|e| LiteAuthError::SystemError(format!("Clipboard write failed: {e}")))
            }
            #[cfg(target_os = "macos")]
            {
                cb.set_text(text.to_string())
                    .map_err(|e| LiteAuthError::SystemError(format!("Clipboard write failed: {e}")))
            }
        })
    }

    fn set_plain_text(&self, text: &str) -> Result<()> {
        self.with_clipboard(|cb| {
            cb.set_text(text.to_string())
                .map_err(|e| LiteAuthError::SystemError(format!("Clipboard write failed: {e}")))
        })
    }

    fn clear(&self) -> Result<()> {
        self.with_clipboard(|cb| {
            cb.clear()
                .map_err(|e| LiteAuthError::SystemError(format!("Clipboard clear failed: {e}")))
        })
    }

    fn get_image_rgba(&self) -> Result<Option<(u32, u32, Vec<u8>)>> {
        self.with_clipboard(|cb| match cb.get_image() {
            Ok(img) => {
                let width = u32::try_from(img.width).map_err(|_| {
                    LiteAuthError::QrDecodeFailed("Clipboard image width overflow".into())
                })?;
                let height = u32::try_from(img.height).map_err(|_| {
                    LiteAuthError::QrDecodeFailed("Clipboard image height overflow".into())
                })?;
                Ok(Some((width, height, img.bytes.into_owned())))
            }
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(e) => Err(LiteAuthError::SystemError(format!(
                "Clipboard image read failed: {e}"
            ))),
        })
    }
}

/// In-memory clipboard backend used for non-Windows test runs.
#[derive(Default)]
pub struct InMemoryClipboardBackend {
    text: Mutex<Option<String>>,
    image: Mutex<Option<(u32, u32, Vec<u8>)>>,
}

impl InMemoryClipboardBackend {
    pub fn set_mock_image(&self, width: u32, height: u32, rgba: Vec<u8>) {
        if let Ok(mut guard) = self.image.lock() {
            *guard = Some((width, height, rgba));
        }
    }
}

impl ClipboardBackend for InMemoryClipboardBackend {
    fn get_text(&self) -> Result<Option<String>> {
        let guard = self
            .text
            .lock()
            .map_err(|_| LiteAuthError::SystemError("Clipboard lock poisoned".into()))?;
        Ok(guard.clone())
    }

    fn set_text(&self, text: &str) -> Result<()> {
        let mut guard = self
            .text
            .lock()
            .map_err(|_| LiteAuthError::SystemError("Clipboard lock poisoned".into()))?;
        *guard = Some(text.to_string());
        Ok(())
    }

    fn clear(&self) -> Result<()> {
        let mut guard = self
            .text
            .lock()
            .map_err(|_| LiteAuthError::SystemError("Clipboard lock poisoned".into()))?;
        *guard = None;
        Ok(())
    }

    fn get_image_rgba(&self) -> Result<Option<(u32, u32, Vec<u8>)>> {
        let guard = self
            .image
            .lock()
            .map_err(|_| LiteAuthError::SystemError("Clipboard lock poisoned".into()))?;
        Ok(guard.clone())
    }
}

pub fn default_clipboard_backend() -> Arc<dyn ClipboardBackend> {
    #[cfg(any(windows, feature = "system-clipboard"))]
    {
        Arc::new(SystemClipboardBackend::new())
    }
    #[cfg(not(any(windows, feature = "system-clipboard")))]
    {
        Arc::new(InMemoryClipboardBackend::default())
    }
}

struct TrackedCopy {
    generation: u64,
    digest: [u8; 32],
    deadline: Option<Instant>,
    worker_started: bool,
    shutdown: bool,
}

impl TrackedCopy {
    fn clear_digest(&mut self) {
        self.digest.zeroize();
        self.deadline = None;
    }
}

impl Drop for TrackedCopy {
    fn drop(&mut self) {
        self.digest.zeroize();
    }
}

/// Manages safe OTP copying with timed auto-clear via a single reusable worker thread.
/// Stores ONLY the SHA-256 hash of the copied code (never plaintext) and serializes
/// clipboard mutations with `io_lock` so an expiring timer can never wipe a newer copy.
pub struct ClipboardManager {
    backend: Arc<dyn ClipboardBackend>,
    io_lock: Arc<Mutex<()>>,
    shared: Arc<(Mutex<TrackedCopy>, Condvar)>,
}

impl ClipboardManager {
    pub fn new(backend: Arc<dyn ClipboardBackend>) -> Self {
        Self {
            backend,
            io_lock: Arc::new(Mutex::new(())),
            shared: Arc::new((
                Mutex::new(TrackedCopy {
                    generation: 0,
                    digest: [0u8; 32],
                    deadline: None,
                    worker_started: false,
                    shutdown: false,
                }),
                Condvar::new(),
            )),
        }
    }

    /// Copies `code` to the clipboard and schedules an auto-clear after `clear_after_secs` (0 = disabled).
    pub fn copy_sensitive(&self, code: &str, clear_after_secs: u32) -> Result<()> {
        let _io = self
            .io_lock
            .lock()
            .map_err(|_| LiteAuthError::SystemError("Clipboard IO lock poisoned".into()))?;
        self.backend.set_text(code)?;
        let digest = sha256_bytes(code.as_bytes());
        let (lock, cvar) = &*self.shared;
        let should_spawn = {
            let mut guard = lock
                .lock()
                .map_err(|_| LiteAuthError::SystemError("Clipboard tracker poisoned".into()))?;
            guard.generation = guard.generation.wrapping_add(1).max(1);
            guard.digest = digest;
            guard.deadline = if clear_after_secs > 0 {
                Some(Instant::now() + Duration::from_secs(u64::from(clear_after_secs)))
            } else {
                None
            };
            let spawn = clear_after_secs > 0 && !guard.worker_started;
            if spawn {
                guard.worker_started = true;
            }
            spawn
        };

        if should_spawn {
            let backend = Arc::clone(&self.backend);
            let io_lock = Arc::clone(&self.io_lock);
            let shared = Arc::clone(&self.shared);
            std::thread::spawn(move || clipboard_clear_worker(backend, io_lock, shared));
        }
        cvar.notify_one();

        Ok(())
    }

    /// Clears the clipboard immediately if it still holds the last sensitive value copied by LiteAuth.
    pub fn clear_if_still_sensitive(&self) -> Result<bool> {
        let _io = self
            .io_lock
            .lock()
            .map_err(|_| LiteAuthError::SystemError("Clipboard IO lock poisoned".into()))?;
        let (lock, cvar) = &*self.shared;
        let snapshot = {
            let mut guard = lock
                .lock()
                .map_err(|_| LiteAuthError::SystemError("Clipboard tracker poisoned".into()))?;
            if guard.generation == 0 || guard.digest == [0u8; 32] {
                return Ok(false);
            }
            let snap = (guard.generation, guard.digest);
            guard.clear_digest();
            snap
        };
        cvar.notify_one();
        let (_gen, mut digest) = snapshot;
        let cleared = clear_backend_if_matches(self.backend.as_ref(), &digest)?;
        digest.zeroize();
        Ok(cleared)
    }

    /// Copies non-sensitive plain text (e.g., Base64 decoded output) via the OS clipboard
    /// without scheduling an OTP auto-clear timer.
    pub fn copy_plain_text(&self, text: &str) -> Result<()> {
        let _io = self
            .io_lock
            .lock()
            .map_err(|_| LiteAuthError::SystemError("Clipboard IO lock poisoned".into()))?;
        self.backend.set_plain_text(text)?;
        let (lock, cvar) = &*self.shared;
        if let Ok(mut guard) = lock.lock() {
            guard.clear_digest();
        }
        cvar.notify_one();
        Ok(())
    }

    /// Reads current text from the OS clipboard.
    pub fn read_text(&self) -> Result<Option<String>> {
        let _io = self
            .io_lock
            .lock()
            .map_err(|_| LiteAuthError::SystemError("Clipboard IO lock poisoned".into()))?;
        self.backend.get_text()
    }

    pub fn read_image_rgba(&self) -> Result<Option<(u32, u32, Vec<u8>)>> {
        self.backend.get_image_rgba()
    }
}

impl Drop for ClipboardManager {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.shared;
        if let Ok(mut guard) = lock.lock() {
            guard.shutdown = true;
            guard.clear_digest();
        }
        cvar.notify_all();
    }
}

fn clipboard_clear_worker(
    backend: Arc<dyn ClipboardBackend>,
    io_lock: Arc<Mutex<()>>,
    shared: Arc<(Mutex<TrackedCopy>, Condvar)>,
) {
    let (lock, cvar) = &*shared;
    let Ok(mut guard) = lock.lock() else {
        return;
    };

    loop {
        if guard.shutdown {
            return;
        }
        match guard.deadline {
            None => {
                let Ok(next) = cvar.wait(guard) else {
                    return;
                };
                guard = next;
            }
            Some(deadline) => {
                let now = Instant::now();
                if now >= deadline {
                    let expected_gen = guard.generation;
                    drop(guard);

                    // Serialize with `copy_sensitive` and re-verify generation under `io_lock`
                    if let Ok(_io) = io_lock.lock() {
                        let maybe_digest = {
                            let Ok(mut recheck) = lock.lock() else {
                                return;
                            };
                            if recheck.generation == expected_gen
                                && recheck.deadline.is_some_and(|d| Instant::now() >= d)
                            {
                                let d = recheck.digest;
                                recheck.clear_digest();
                                Some(d)
                            } else {
                                None
                            }
                        };
                        if let Some(mut digest) = maybe_digest {
                            let _ = clear_backend_if_matches(backend.as_ref(), &digest);
                            digest.zeroize();
                        }
                    }

                    let Ok(relocked) = lock.lock() else {
                        return;
                    };
                    guard = relocked;
                } else {
                    let wait_for = deadline.saturating_duration_since(now);
                    let Ok((next, _)) = cvar.wait_timeout(guard, wait_for) else {
                        return;
                    };
                    guard = next;
                }
            }
        }
    }
}

fn clear_backend_if_matches(
    backend: &dyn ClipboardBackend,
    expected_digest: &[u8; 32],
) -> Result<bool> {
    if let Ok(Some(current)) = backend.get_text() {
        let current = Zeroizing::new(current);
        if sha256_bytes(current.as_bytes()) == *expected_digest {
            backend.clear()?;
            return Ok(true);
        }
    }
    Ok(false)
}

fn sha256_bytes(input: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(input);
    let out = hasher.finalize();
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&out);
    arr
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_removes_otp_only_if_user_has_not_overwritten_clipboard() {
        let backend = Arc::new(InMemoryClipboardBackend::default());
        let mgr = ClipboardManager::new(backend.clone());

        mgr.copy_sensitive("482910", 0).unwrap();
        assert_eq!(backend.get_text().unwrap().as_deref(), Some("482910"));

        // Still matches OTP -> gets cleared
        assert!(mgr.clear_if_still_sensitive().unwrap());
        assert_eq!(backend.get_text().unwrap(), None);

        // Second call is a no-op since digest was cleared/zeroized
        assert!(!mgr.clear_if_still_sensitive().unwrap());

        // User copies something else after OTP -> must NOT be cleared
        mgr.copy_sensitive("905317", 0).unwrap();
        backend.set_text("user-new-text").unwrap();
        assert!(!mgr.clear_if_still_sensitive().unwrap());
        assert_eq!(
            backend.get_text().unwrap().as_deref(),
            Some("user-new-text")
        );
    }

    #[test]
    fn scheduled_auto_clear_fires_after_timeout() {
        let backend = Arc::new(InMemoryClipboardBackend::default());
        let mgr = ClipboardManager::new(backend.clone());

        mgr.copy_sensitive("114829", 1).unwrap();
        assert_eq!(backend.get_text().unwrap().as_deref(), Some("114829"));

        std::thread::sleep(Duration::from_millis(1_250));
        assert_eq!(backend.get_text().unwrap(), None);
    }

    #[test]
    fn plain_text_copy_and_read_roundtrip_clears_sensitive_tracker() {
        let backend = Arc::new(InMemoryClipboardBackend::default());
        let mgr = ClipboardManager::new(backend.clone());

        mgr.copy_sensitive("482910", 0).unwrap();
        mgr.copy_plain_text("Hello, Base64!").unwrap();
        assert_eq!(mgr.read_text().unwrap().as_deref(), Some("Hello, Base64!"));
        // Subsequent sensitive clear must not wipe plain text
        assert!(!mgr.clear_if_still_sensitive().unwrap());
        assert_eq!(mgr.read_text().unwrap().as_deref(), Some("Hello, Base64!"));
    }
}
