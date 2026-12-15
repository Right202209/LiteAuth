use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_global_shortcut::GlobalShortcutExt;
use zeroize::Zeroizing;

use crate::commands::{
    AppState, CopyOtpResult, ParseUriReport, ParsedAccountPreview, SystemClockInfo,
};
use crate::error::{IpcError, LiteAuthError};
use crate::qr::{ScreenCapturePreview, ScreenRegion};
#[cfg(windows)]
use crate::system::tray::QUICK_POPUP_LABEL;
use crate::system::tray::{
    hide_quick_popup as hide_popup_window, persist_main_window_geometry, show_main_window,
    toggle_main_window, MAIN_WINDOW_LABEL,
};
#[cfg(windows)]
use crate::system::windows_security::set_window_display_affinity;
use crate::vault::model::{
    AccountOtpView, AddAccountInput, BatchImportResult, RevealedAccountSecret, UpdateAccountInput,
    VaultSettings, VaultStatus,
};

fn require_main_window(window: &WebviewWindow) -> Result<(), IpcError> {
    if window.label() != MAIN_WINDOW_LABEL {
        return Err(IpcError::from(LiteAuthError::SystemError(
            "Operation is restricted to the main window".into(),
        )));
    }
    Ok(())
}

fn emit_pending_lock_if_needed(app: &AppHandle, state: &AppState) {
    if state.take_pending_lock_broadcast() {
        let _ = app.emit("vault-locked", ());
    }
}

#[tauri::command]
pub fn get_vault_status(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<VaultStatus, IpcError> {
    let res = state.get_vault_status();
    emit_pending_lock_if_needed(&app, &state);
    res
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
        if let Some(main_win) = app.get_webview_window(MAIN_WINDOW_LABEL) {
            let _ = apply_runtime_settings(&app, &main_win, &status.settings, status.portable_mode);
        } else {
            let _ = apply_runtime_settings(&app, &window, &status.settings, status.portable_mode);
        }
        let _ = app.emit("vault-unlocked", ());
    }
    Ok(status)
}

#[tauri::command]
pub fn lock_vault(app: AppHandle, state: State<'_, AppState>) -> Result<VaultStatus, IpcError> {
    let status = state.lock_vault()?;
    let _ = state.take_pending_lock_broadcast();
    let _ = app.emit("vault-locked", ());
    Ok(status)
}

#[tauri::command]
pub fn list_accounts(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Vec<AccountOtpView>, IpcError> {
    require_main_window(&window)?;
    let res = state.list_accounts();
    emit_pending_lock_if_needed(&app, &state);
    res
}

#[tauri::command]
pub fn list_quick_accounts(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<AccountOtpView>, IpcError> {
    let res = state.list_quick_accounts();
    emit_pending_lock_if_needed(&app, &state);
    res
}

#[tauri::command]
pub fn add_account(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    input: AddAccountInput,
) -> Result<AccountOtpView, IpcError> {
    require_main_window(&window)?;
    let res = state.add_account(input);
    emit_pending_lock_if_needed(&app, &state);
    let created = res?;
    let _ = app.emit("vault-updated", ());
    Ok(created)
}

#[tauri::command]
pub fn add_accounts_batch(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    inputs: Vec<AddAccountInput>,
) -> Result<Vec<AccountOtpView>, IpcError> {
    require_main_window(&window)?;
    let res = state.add_accounts_batch(inputs);
    emit_pending_lock_if_needed(&app, &state);
    let created = res?;
    let _ = app.emit("vault-updated", ());
    Ok(created)
}

#[tauri::command]
pub fn add_accounts_batch_detailed(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    inputs: Vec<AddAccountInput>,
    skip_invalid: bool,
) -> Result<BatchImportResult, IpcError> {
    require_main_window(&window)?;
    let res = state.add_accounts_batch_detailed(inputs, skip_invalid);
    emit_pending_lock_if_needed(&app, &state);
    let report = res?;
    if !report.imported.is_empty() {
        let _ = app.emit("vault-updated", ());
    }
    Ok(report)
}

#[tauri::command]
pub fn dismiss_recovery_notice(
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<(), IpcError> {
    require_main_window(&window)?;
    state.dismiss_recovery_notice()
}

#[tauri::command]
pub fn reset_corrupted_vault(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<VaultStatus, IpcError> {
    require_main_window(&window)?;
    let status = state.reset_corrupted_vault()?;
    if status.unlocked {
        let _ = apply_runtime_settings(&app, &window, &status.settings, status.portable_mode);
        let _ = app.emit("vault-unlocked", ());
    }
    Ok(status)
}

#[tauri::command]
pub fn recover_vault_from_backup(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    backup_base64: String,
    passphrase: String,
) -> Result<VaultStatus, IpcError> {
    require_main_window(&window)?;
    let passphrase = Zeroizing::new(passphrase);
    let status = state.recover_vault_from_backup(&backup_base64, &passphrase)?;
    if status.unlocked {
        let _ = apply_runtime_settings(&app, &window, &status.settings, status.portable_mode);
        let _ = app.emit("vault-unlocked", ());
    }
    Ok(status)
}

#[tauri::command]
pub fn copy_plain_text(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    text: String,
) -> Result<(), IpcError> {
    require_main_window(&window)?;
    let res = state.copy_plain_text(&text);
    emit_pending_lock_if_needed(&app, &state);
    res
}

#[tauri::command]
pub fn read_clipboard_text(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Option<String>, IpcError> {
    require_main_window(&window)?;
    let res = state.read_clipboard_text();
    emit_pending_lock_if_needed(&app, &state);
    res
}

#[tauri::command]
pub fn update_account(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    input: UpdateAccountInput,
) -> Result<AccountOtpView, IpcError> {
    require_main_window(&window)?;
    let res = state.update_account(input);
    emit_pending_lock_if_needed(&app, &state);
    let updated = res?;
    let _ = app.emit("vault-updated", ());
    Ok(updated)
}

#[tauri::command]
pub fn delete_account(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), IpcError> {
    require_main_window(&window)?;
    let res = state.delete_account(&id);
    emit_pending_lock_if_needed(&app, &state);
    res?;
    let _ = app.emit("vault-updated", ());
    Ok(())
}

#[tauri::command]
pub fn reorder_accounts(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    ordered_ids: Vec<String>,
) -> Result<(), IpcError> {
    require_main_window(&window)?;
    let res = state.reorder_accounts(ordered_ids);
    emit_pending_lock_if_needed(&app, &state);
    res?;
    let _ = app.emit("vault-updated", ());
    Ok(())
}

#[tauri::command]
pub fn increment_hotp(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<AccountOtpView, IpcError> {
    let res = state.increment_hotp(&id);
    emit_pending_lock_if_needed(&app, &state);
    let updated = res?;
    let _ = app.emit("vault-updated", ());
    Ok(updated)
}

#[tauri::command]
pub fn copy_account_otp(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<CopyOtpResult, IpcError> {
    let res = state.copy_account_otp(&id);
    emit_pending_lock_if_needed(&app, &state);
    res
}

#[tauri::command]
pub fn reveal_account_secret(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
    master_password: Option<String>,
) -> Result<RevealedAccountSecret, IpcError> {
    require_main_window(&window)?;
    let res = state.reveal_account_secret(&id, master_password);
    emit_pending_lock_if_needed(&app, &state);
    res
}

#[tauri::command]
pub fn parse_uri(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    raw_uri: String,
) -> Result<Vec<ParsedAccountPreview>, IpcError> {
    require_main_window(&window)?;
    let raw_uri = Zeroizing::new(raw_uri);
    let res = state.parse_uri(&raw_uri);
    emit_pending_lock_if_needed(&app, &state);
    res
}

#[tauri::command]
pub fn parse_uri_detailed(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    raw_uri: String,
) -> Result<ParseUriReport, IpcError> {
    require_main_window(&window)?;
    let raw_uri = Zeroizing::new(raw_uri);
    let res = state.parse_uri_detailed(&raw_uri);
    emit_pending_lock_if_needed(&app, &state);
    res
}

#[tauri::command]
pub fn decode_qr_image_base64(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    image_base64: String,
) -> Result<Vec<ParsedAccountPreview>, IpcError> {
    require_main_window(&window)?;
    let image_base64 = Zeroizing::new(image_base64);
    let res = state.decode_qr_image_base64(&image_base64);
    emit_pending_lock_if_needed(&app, &state);
    res
}

#[tauri::command]
pub fn decode_qr_from_clipboard(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Vec<ParsedAccountPreview>, IpcError> {
    require_main_window(&window)?;
    let res = state.decode_qr_from_clipboard();
    emit_pending_lock_if_needed(&app, &state);
    res
}

#[tauri::command]
pub fn begin_screen_snip(
    app: AppHandle,
    state: State<'_, AppState>,
    window: WebviewWindow,
) -> Result<ScreenCapturePreview, IpcError> {
    require_main_window(&window)?;
    let was_visible = window.is_visible().unwrap_or(true);
    if was_visible {
        let _ = window.hide();
        std::thread::sleep(std::time::Duration::from_millis(160));
    }
    let result = state.begin_screen_snip();
    emit_pending_lock_if_needed(&app, &state);
    if was_visible {
        let _ = window.show();
        let _ = window.set_focus();
    }
    result
}

#[tauri::command]
pub fn finish_screen_snip(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    region: ScreenRegion,
) -> Result<Vec<ParsedAccountPreview>, IpcError> {
    require_main_window(&window)?;
    let res = state.finish_screen_snip(region);
    emit_pending_lock_if_needed(&app, &state);
    res
}

#[tauri::command]
pub fn cancel_screen_snip(
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<(), IpcError> {
    require_main_window(&window)?;
    state.cancel_screen_snip()
}

#[tauri::command]
pub fn set_master_password(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    current_password: Option<String>,
    new_password: String,
) -> Result<VaultStatus, IpcError> {
    require_main_window(&window)?;
    let res = state.set_master_password(current_password, new_password);
    emit_pending_lock_if_needed(&app, &state);
    let status = res?;
    let _ = app.emit("vault-updated", ());
    Ok(status)
}

#[tauri::command]
pub fn remove_master_password(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    current_password: String,
) -> Result<VaultStatus, IpcError> {
    require_main_window(&window)?;
    let res = state.remove_master_password(current_password);
    emit_pending_lock_if_needed(&app, &state);
    let status = res?;
    let _ = app.emit("vault-updated", ());
    Ok(status)
}

#[tauri::command]
pub fn update_settings(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    settings: VaultSettings,
) -> Result<VaultSettings, IpcError> {
    require_main_window(&window)?;
    let status_res = state.get_vault_status();
    emit_pending_lock_if_needed(&app, &state);
    let portable_mode = status_res?.portable_mode;
    let res = state.update_settings(settings);
    emit_pending_lock_if_needed(&app, &state);
    let saved = res?;
    let target_win = app.get_webview_window(MAIN_WINDOW_LABEL).unwrap_or(window);
    apply_runtime_settings(&app, &target_win, &saved, portable_mode)?;
    let _ = app.emit("vault-updated", ());
    Ok(saved)
}

#[tauri::command]
pub fn set_always_on_top(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<bool, IpcError> {
    require_main_window(&window)?;
    if !state.is_vault_unlocked() {
        emit_pending_lock_if_needed(&app, &state);
        return Err(IpcError::from(LiteAuthError::VaultLocked));
    }
    window
        .set_always_on_top(enabled)
        .map_err(|e| IpcError::from(LiteAuthError::SystemError(e.to_string())))?;
    let mut current = state.get_vault_status()?.settings;
    current.always_on_top = enabled;
    let _ = state.update_settings(current);
    Ok(enabled)
}

#[tauri::command]
pub fn hide_window(app: AppHandle, window: WebviewWindow) -> Result<(), IpcError> {
    if window.label() == MAIN_WINDOW_LABEL {
        persist_main_window_geometry(&app);
        let _ = window.emit("main-window-hidden", ());
    }
    window
        .hide()
        .map_err(|e| IpcError::from(LiteAuthError::SystemError(e.to_string())))
}

#[tauri::command]
pub fn hide_quick_popup(app: AppHandle) -> Result<(), IpcError> {
    hide_popup_window(&app);
    Ok(())
}

#[tauri::command]
pub fn open_main_window(
    app: AppHandle,
    state: State<'_, AppState>,
    action: Option<String>,
) -> Result<(), IpcError> {
    show_main_window(&app);
    let unlocked = state.is_vault_unlocked();
    emit_pending_lock_if_needed(&app, &state);
    if unlocked {
        if let Some(valid_action) = action
            .as_deref()
            .filter(|a| matches!(*a, "add" | "settings"))
        {
            if let Some(main_win) = app.get_webview_window(MAIN_WINDOW_LABEL) {
                let _ = main_win.emit("main-window-action", valid_action);
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub fn quit_app(app: AppHandle, state: State<'_, AppState>) -> Result<(), IpcError> {
    persist_main_window_geometry(&app);
    let _ = state.lock_vault();
    let _ = state.clear_clipboard_if_sensitive();
    app.exit(0);
    Ok(())
}

#[tauri::command]
pub fn export_backup_base64(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    passphrase: String,
) -> Result<String, IpcError> {
    require_main_window(&window)?;
    let passphrase = Zeroizing::new(passphrase);
    let res = state.export_backup_base64(&passphrase);
    emit_pending_lock_if_needed(&app, &state);
    res
}

#[tauri::command]
pub fn import_backup_base64(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    backup_base64: String,
    passphrase: String,
    replace_existing: bool,
) -> Result<usize, IpcError> {
    require_main_window(&window)?;
    let passphrase = Zeroizing::new(passphrase);
    let res = state.import_backup_base64(&backup_base64, &passphrase, replace_existing);
    emit_pending_lock_if_needed(&app, &state);
    let count = res?;
    let _ = app.emit("vault-updated", ());
    Ok(count)
}

#[tauri::command]
pub fn get_system_clock(state: State<'_, AppState>) -> SystemClockInfo {
    state.get_system_clock()
}

pub fn apply_runtime_settings(
    app: &AppHandle,
    window: &WebviewWindow,
    settings: &VaultSettings,
    portable_mode: bool,
) -> Result<(), IpcError> {
    window
        .set_always_on_top(settings.always_on_top)
        .map_err(|e| IpcError::from(LiteAuthError::SystemError(e.to_string())))?;

    #[cfg(windows)]
    {
        if let Ok(hwnd) = window.hwnd() {
            set_window_display_affinity(hwnd.0 as isize, settings.anti_screen_capture)
                .map_err(IpcError::from)?;
        }

        // Apply anti-screen-capture to the quick-popup window as well
        if let Some(popup) = app.get_webview_window(QUICK_POPUP_LABEL) {
            if let Ok(hwnd) = popup.hwnd() {
                set_window_display_affinity(hwnd.0 as isize, settings.anti_screen_capture)
                    .map_err(IpcError::from)?;
            }
        }
    }

    // Portable mode does NOT write Windows Registry autostart entries to the host OS.
    if !portable_mode {
        let autolaunch = app.autolaunch();
        if settings.autostart {
            let _ = autolaunch.enable();
        } else {
            let _ = autolaunch.disable();
        }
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
