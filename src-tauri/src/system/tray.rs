use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::commands::AppState;
use crate::vault::model::AuthMode;

pub const TRAY_ID: &str = "liteauth-tray";
pub const MENU_SHOW: &str = "tray-show";
pub const MENU_LOCK: &str = "tray-lock";
pub const MENU_QUIT: &str = "tray-quit";

/// Initializes the Windows system tray icon with left-click toggle and right-click context menu.
pub fn setup_tray<R: Runtime>(app: &tauri::App<R>) -> tauri::Result<()> {
    let show_item = MenuItem::with_id(app, MENU_SHOW, "打开主窗口", true, None::<&str>)?;
    let lock_item = MenuItem::with_id(app, MENU_LOCK, "立即锁定", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, MENU_QUIT, "退出 LiteAuth", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show_item, &lock_item, &quit_item])?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("LiteAuth — 2FA Authenticator")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app_handle, event| match event.id().as_ref() {
            MENU_SHOW => show_main_window(app_handle),
            MENU_LOCK => {
                if let Some(state) = app_handle.try_state::<AppState>() {
                    if let Ok(status) = state.get_vault_status() {
                        if status.auth_mode == AuthMode::MasterPassword {
                            let _ = state.lock_vault();
                            let _ = app_handle.emit("vault-locked", ());
                        } else {
                            // DPAPI mode has no master password; clear sensitive clipboard and hide window
                            let _ = state.clear_clipboard_if_sensitive();
                            if let Some(win) = app_handle.get_webview_window("main") {
                                let _ = win.hide();
                            }
                        }
                    }
                }
            }
            MENU_QUIT => {
                if let Some(state) = app_handle.try_state::<AppState>() {
                    let _ = state.lock_vault();
                    let _ = state.clear_clipboard_if_sensitive();
                }
                app_handle.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    let _tray = builder.build(app)?;
    Ok(())
}

pub fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

pub fn toggle_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(win) = app.get_webview_window("main") {
        let visible = win.is_visible().unwrap_or(false);
        let minimized = win.is_minimized().unwrap_or(false);
        if visible && !minimized {
            let _ = win.hide();
        } else {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
        }
    }
}
