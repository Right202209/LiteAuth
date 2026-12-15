pub mod commands;
pub mod error;
pub mod otp;
pub mod qr;
pub mod system;
pub mod vault;

#[cfg(any(windows, feature = "desktop-runtime"))]
pub fn run() {
    use commands::tauri_commands::{self, apply_runtime_settings};
    use commands::AppState;
    use system::tray::{
        cache_main_window_geometry, persist_main_window_geometry, restore_main_window_geometry,
        setup_tray, MAIN_WINDOW_LABEL, QUICK_POPUP_LABEL,
    };
    use system::window_geometry::has_silent_flag;
    use system::windows_security::is_windows_workstation_locked;
    use tauri::{Emitter, Manager, WindowEvent};

    let silent_launch = has_silent_flag(std::env::args());
    let app_state = AppState::new_default().expect("failed to initialize LiteAuth vault");

    tauri::Builder::default()
        .manage(app_state)
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .args(["--silent"])
                .build(),
        )
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(move |app| {
            setup_tray(app)?;

            restore_main_window_geometry(app.handle());

            if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
                if let Some(state) = app.try_state::<AppState>() {
                    if let Ok(status) = state.get_vault_status() {
                        if status.unlocked {
                            let _ = apply_runtime_settings(
                                app.handle(),
                                &window,
                                &status.settings,
                                status.portable_mode,
                            );
                        }
                    }
                }
                if !silent_launch {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }

            // Background security monitor: enforces idle auto-lock and Windows session lock (Win+L)
            let monitor_handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(2));
                if let Some(state) = monitor_handle.try_state::<AppState>() {
                    let locked_by_idle = state.check_and_enforce_idle_lock();
                    let locked_by_session = if !locked_by_idle
                        && state.should_lock_on_windows_lock()
                        && is_windows_workstation_locked()
                    {
                        let _ = state.lock_vault();
                        true
                    } else {
                        false
                    };
                    if locked_by_idle || locked_by_session || state.take_pending_lock_broadcast() {
                        let _ = state.take_pending_lock_broadcast();
                        let _ = monitor_handle.emit("vault-locked", ());
                    }
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| match window.label() {
            QUICK_POPUP_LABEL => match event {
                WindowEvent::Focused(false) => {
                    if let Some(state) = window.app_handle().try_state::<AppState>() {
                        state.mark_popup_blur_hidden();
                    }
                    let _ = window.emit("quick-popup-hidden", ());
                    let _ = window.hide();
                }
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = window.emit("quick-popup-hidden", ());
                    let _ = window.hide();
                }
                _ => {}
            },
            MAIN_WINDOW_LABEL => match event {
                WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                    cache_main_window_geometry(window.app_handle());
                }
                WindowEvent::CloseRequested { api, .. } => {
                    persist_main_window_geometry(window.app_handle());
                    let close_to_tray = window
                        .app_handle()
                        .try_state::<AppState>()
                        .map(|s| s.get_prefs().close_to_tray)
                        .unwrap_or(true);
                    if close_to_tray {
                        api.prevent_close();
                        let _ = window.emit("main-window-hidden", ());
                        let _ = window.hide();
                    } else {
                        if let Some(state) = window.app_handle().try_state::<AppState>() {
                            let _ = state.lock_vault();
                            let _ = state.clear_clipboard_if_sensitive();
                        }
                        window.app_handle().exit(0);
                    }
                }
                _ => {}
            },
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            tauri_commands::get_vault_status,
            tauri_commands::unlock_vault,
            tauri_commands::lock_vault,
            tauri_commands::list_accounts,
            tauri_commands::list_quick_accounts,
            tauri_commands::add_account,
            tauri_commands::add_accounts_batch,
            tauri_commands::add_accounts_batch_detailed,
            tauri_commands::dismiss_recovery_notice,
            tauri_commands::reset_corrupted_vault,
            tauri_commands::recover_vault_from_backup,
            tauri_commands::copy_plain_text,
            tauri_commands::read_clipboard_text,
            tauri_commands::update_account,
            tauri_commands::delete_account,
            tauri_commands::reorder_accounts,
            tauri_commands::increment_hotp,
            tauri_commands::copy_account_otp,
            tauri_commands::reveal_account_secret,
            tauri_commands::parse_uri,
            tauri_commands::parse_uri_detailed,
            tauri_commands::decode_qr_image_base64,
            tauri_commands::decode_qr_from_clipboard,
            tauri_commands::begin_screen_snip,
            tauri_commands::finish_screen_snip,
            tauri_commands::cancel_screen_snip,
            tauri_commands::set_master_password,
            tauri_commands::remove_master_password,
            tauri_commands::update_settings,
            tauri_commands::set_always_on_top,
            tauri_commands::hide_window,
            tauri_commands::hide_quick_popup,
            tauri_commands::open_main_window,
            tauri_commands::quit_app,
            tauri_commands::export_backup_base64,
            tauri_commands::import_backup_base64,
            tauri_commands::get_system_clock,
        ])
        .run(tauri::generate_context!())
        .expect("error while running LiteAuth");
}

#[cfg(not(any(windows, feature = "desktop-runtime")))]
pub fn run() {
    eprintln!(
        "LiteAuth desktop runtime requires Windows or building with `--features desktop-runtime`."
    );
}
