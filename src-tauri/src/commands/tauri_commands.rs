use tauri::{AppHandle, State, WebviewWindow};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_global_shortcut::GlobalShortcutExt;
use zeroize::Zeroizing;

use crate::commands::{AppState, CopyOtpResult, ParsedAccountPreview, SystemClockInfo};
use crate::error::{IpcError, LiteAuthError};
use crate::qr::{ScreenCapturePreview, ScreenRegion};
use crate::system::tray::toggle_main_window;
use crate::system::windows_security::set_window_display_affinity;
use crate::vault::model::{
    AccountOtpView, AddAccountInput, RevealedAccountSecret, UpdateAccountInput, VaultSettings,
    VaultStatus,
};

#[tauri::command]
pub fn get_vault_status(state: State<'_, AppState>) -> Result<VaultStatus, IpcError> {
    state.get_vault_status()
}

#[tauri::command]
pub fn unlock_vault(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    password: Option<String>,
) -> Result<VaultStatus, IpcError> {
    let status = state.unlock_vault(password)?;
    if status.unlocked {
        let _ = apply_runtime_settings(&app, &window, &status.settings);
    }
    Ok(status)
}

#[tauri::command]
pub fn lock_vault(state: State<'_, AppState>) -> Result<VaultStatus, IpcError> {
    state.lock_vault()
}

#[tauri::command]
pub fn list_accounts(state: State<'_, AppState>) -> Result<Vec<AccountOtpView>, IpcError> {
    state.list_accounts()
}

#[tauri::command]
pub fn add_account(
    state: State<'_, AppState>,
    input: AddAccountInput,
) -> Result<AccountOtpView, IpcError> {
    state.add_account(input)
}

#[tauri::command]
pub fn add_accounts_batch(
    state: State<'_, AppState>,
    inputs: Vec<AddAccountInput>,
) -> Result<Vec<AccountOtpView>, IpcError> {
    state.add_accounts_batch(inputs)
}

#[tauri::command]
pub fn update_account(
    state: State<'_, AppState>,
    input: UpdateAccountInput,
) -> Result<AccountOtpView, IpcError> {
    state.update_account(input)
}

#[tauri::command]
pub fn delete_account(state: State<'_, AppState>, id: String) -> Result<(), IpcError> {
    state.delete_account(&id)
}

#[tauri::command]
pub fn reorder_accounts(
    state: State<'_, AppState>,
    ordered_ids: Vec<String>,
) -> Result<(), IpcError> {
    state.reorder_accounts(ordered_ids)
}

#[tauri::command]
pub fn increment_hotp(state: State<'_, AppState>, id: String) -> Result<AccountOtpView, IpcError> {
    state.increment_hotp(&id)
}

#[tauri::command]
pub fn copy_account_otp(state: State<'_, AppState>, id: String) -> Result<CopyOtpResult, IpcError> {
    state.copy_account_otp(&id)
}

#[tauri::command]
pub fn reveal_account_secret(
    state: State<'_, AppState>,
    id: String,
    master_password: Option<String>,
) -> Result<RevealedAccountSecret, IpcError> {
    state.reveal_account_secret(&id, master_password)
}

#[tauri::command]
pub fn parse_uri(
    state: State<'_, AppState>,
    raw_uri: String,
) -> Result<Vec<ParsedAccountPreview>, IpcError> {
    let raw_uri = Zeroizing::new(raw_uri);
    state.parse_uri(&raw_uri)
}

#[tauri::command]
pub fn decode_qr_image_base64(
    state: State<'_, AppState>,
    image_base64: String,
) -> Result<Vec<ParsedAccountPreview>, IpcError> {
    state.decode_qr_image_base64(&image_base64)
}

#[tauri::command]
pub fn decode_qr_from_clipboard(
    state: State<'_, AppState>,
) -> Result<Vec<ParsedAccountPreview>, IpcError> {
    state.decode_qr_from_clipboard()
}

#[tauri::command]
pub fn begin_screen_snip(
    state: State<'_, AppState>,
    window: WebviewWindow,
) -> Result<ScreenCapturePreview, IpcError> {
    let was_visible = window.is_visible().unwrap_or(true);
    if was_visible {
        let _ = window.hide();
        std::thread::sleep(std::time::Duration::from_millis(160));
    }
    let result = state.begin_screen_snip();
    if was_visible {
        let _ = window.show();
        let _ = window.set_focus();
    }
    result
}

#[tauri::command]
pub fn finish_screen_snip(
    state: State<'_, AppState>,
    region: ScreenRegion,
) -> Result<Vec<ParsedAccountPreview>, IpcError> {
    state.finish_screen_snip(region)
}

#[tauri::command]
pub fn cancel_screen_snip(state: State<'_, AppState>) -> Result<(), IpcError> {
    state.cancel_screen_snip()
}

#[tauri::command]
pub fn set_master_password(
    state: State<'_, AppState>,
    current_password: Option<String>,
    new_password: String,
) -> Result<VaultStatus, IpcError> {
    state.set_master_password(current_password, new_password)
}

#[tauri::command]
pub fn remove_master_password(
    state: State<'_, AppState>,
    current_password: String,
) -> Result<VaultStatus, IpcError> {
    state.remove_master_password(current_password)
}

#[tauri::command]
pub fn update_settings(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    settings: VaultSettings,
) -> Result<VaultSettings, IpcError> {
    let saved = state.update_settings(settings)?;
    apply_runtime_settings(&app, &window, &saved)?;
    Ok(saved)
}

#[tauri::command]
pub fn set_always_on_top(
    window: WebviewWindow,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<bool, IpcError> {
    window
        .set_always_on_top(enabled)
        .map_err(|e| IpcError::from(LiteAuthError::SystemError(e.to_string())))?;
    let mut current = state.get_vault_status()?.settings;
    current.always_on_top = enabled;
    let _ = state.update_settings(current);
    Ok(enabled)
}

#[tauri::command]
pub fn hide_window(window: WebviewWindow) -> Result<(), IpcError> {
    window
        .hide()
        .map_err(|e| IpcError::from(LiteAuthError::SystemError(e.to_string())))
}

#[tauri::command]
pub fn export_backup_base64(
    state: State<'_, AppState>,
    passphrase: String,
) -> Result<String, IpcError> {
    let passphrase = Zeroizing::new(passphrase);
    state.export_backup_base64(&passphrase)
}

#[tauri::command]
pub fn import_backup_base64(
    state: State<'_, AppState>,
    backup_base64: String,
    passphrase: String,
    replace_existing: bool,
) -> Result<usize, IpcError> {
    let passphrase = Zeroizing::new(passphrase);
    state.import_backup_base64(&backup_base64, &passphrase, replace_existing)
}

#[tauri::command]
pub fn get_system_clock(state: State<'_, AppState>) -> SystemClockInfo {
    state.get_system_clock()
}

pub fn apply_runtime_settings(
    app: &AppHandle,
    window: &WebviewWindow,
    settings: &VaultSettings,
) -> Result<(), IpcError> {
    window
        .set_always_on_top(settings.always_on_top)
        .map_err(|e| IpcError::from(LiteAuthError::SystemError(e.to_string())))?;

    if let Ok(hwnd) = window.hwnd() {
        set_window_display_affinity(hwnd.0 as isize, settings.anti_screen_capture)
            .map_err(IpcError::from)?;
    }

    let autolaunch = app.autolaunch();
    if settings.autostart {
        let _ = autolaunch.enable();
    } else {
        let _ = autolaunch.disable();
    }

    let shortcuts = app.global_shortcut();
    let _ = shortcuts.unregister_all();
    let trimmed = settings.global_hotkey.trim();
    if !trimmed.is_empty() {
        let _ = shortcuts.on_shortcut(trimmed, |app_handle, _shortcut, event| {
            if event.state == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                toggle_main_window(app_handle);
            }
        });
    }

    Ok(())
}
