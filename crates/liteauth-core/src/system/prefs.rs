use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{LiteAuthError, Result};
use crate::system::window_geometry::WindowGeometry;
use crate::vault::model::{ThemeMode, VaultSettings};
use crate::vault::storage::atomic_write_bytes;

/// Non-sensitive desktop preferences stored outside the encrypted vault (`prefs.json`)
/// so window bounds, theme, and tray behavior are available immediately at startup even when locked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppPrefs {
    pub main_window: Option<WindowGeometry>,
    pub theme: ThemeMode,
    pub close_to_tray: bool,
    pub tray_swap_clicks: bool,
    pub popup_sort_recent: bool,
}

impl Default for AppPrefs {
    fn default() -> Self {
        Self {
            main_window: None,
            theme: ThemeMode::System,
            close_to_tray: true,
            tray_swap_clicks: false,
            popup_sort_recent: false,
        }
    }
}

impl AppPrefs {
    /// Updates non-sensitive UI preferences from `VaultSettings`.
    pub fn sync_from_vault_settings(&mut self, settings: &VaultSettings) {
        self.theme = settings.theme;
        self.close_to_tray = settings.close_to_tray;
        self.tray_swap_clicks = settings.tray_swap_clicks;
        self.popup_sort_recent = settings.popup_sort_recent;
    }

    /// Applies persisted non-sensitive preferences onto a fallback `VaultSettings` (e.g. while locked).
    pub fn apply_to_locked_settings(&self, settings: &mut VaultSettings) {
        settings.theme = self.theme;
        settings.close_to_tray = self.close_to_tray;
        settings.tray_swap_clicks = self.tray_swap_clicks;
        settings.popup_sort_recent = self.popup_sort_recent;
    }
}

/// Atomic file store for non-sensitive `prefs.json`.
#[derive(Debug, Clone)]
pub struct PrefsStore {
    path: PathBuf,
}

impl PrefsStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads `prefs.json`, falling back gracefully to defaults if missing or corrupted.
    pub fn load(&self) -> AppPrefs {
        let Ok(bytes) = fs::read(&self.path) else {
            return AppPrefs::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    /// Atomically persists `prefs.json` (`tmp -> sync_all -> replace`).
    pub fn save(&self, prefs: &AppPrefs) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                LiteAuthError::IoError(format!("Failed creating prefs directory: {e}"))
            })?;
        }
        let bytes = serde_json::to_vec_pretty(prefs)
            .map_err(|e| LiteAuthError::IoError(format!("Failed serializing prefs: {e}")))?;
        atomic_write_bytes(&self.path, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_prefs_atomically_and_recovers_from_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let store = PrefsStore::new(dir.path().join("prefs.json"));

        // Missing file -> defaults
        assert_eq!(store.load(), AppPrefs::default());

        let prefs = AppPrefs {
            main_window: Some(WindowGeometry {
                x: 120,
                y: 80,
                width: 400,
                height: 680,
            }),
            theme: ThemeMode::Dark,
            close_to_tray: false,
            tray_swap_clicks: true,
            popup_sort_recent: true,
        };
        store.save(&prefs).unwrap();
        assert_eq!(store.load(), prefs);

        // Corrupted JSON -> graceful fallback to defaults
        fs::write(store.path(), b"{invalid-json").unwrap();
        assert_eq!(store.load(), AppPrefs::default());
    }
}
