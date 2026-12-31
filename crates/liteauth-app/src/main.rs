#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    px, size, App, AppContext, Entity, QuitMode, TitlebarOptions, WindowHandle, WindowId,
    WindowKind, WindowOptions,
};
use liteauth_app::actions;
use liteauth_app::app_controller::{AppController, AppEvent, GlobalAppController};
use liteauth_app::assets::LiteAuthAssets;
use liteauth_app::desktop::autostart::sync_autostart;
use liteauth_app::desktop::hotkey::GlobalHotkeyController;
use liteauth_app::desktop::tray::{start_system_tray, DesktopCommand};
use liteauth_app::desktop::window_ops::{
    apply_always_on_top, apply_display_affinity, capture_window_geometry,
    resolve_main_window_bounds, resolve_quick_popup_bounds, MAIN_MIN_HEIGHT, MAIN_MIN_WIDTH,
};
use liteauth_app::ui::views::main_window::MainWindow;
use liteauth_app::ui::views::quick_popup::QuickPopupWindow;
use liteauth_core::state::AppState;
use liteauth_core::system::window_geometry::{has_silent_flag, RectI32};

#[cfg(test)]
mod tray_tests;

const BLUR_TOGGLE_DEBOUNCE_MS: u64 = 250;

fn quit_mode_for_tray(tray_available: bool) -> QuitMode {
    // Tray toggles and popup dismissal can both leave the app with zero windows.
    if tray_available {
        QuitMode::Explicit
    } else {
        QuitMode::LastWindowClosed
    }
}

struct WindowCoordinator {
    main_window: Option<WindowHandle<MainWindow>>,
    main_window_id: Option<WindowId>,
    opening_main: bool,
    quick_popup: Option<WindowHandle<QuickPopupWindow>>,
    quick_popup_id: Option<WindowId>,
    opening_popup: bool,
    cancel_opening_popup: bool,
    hotkey_controller: GlobalHotkeyController,
    quitting: bool,
}

fn main() {
    let silent_launch = has_silent_flag(std::env::args());
    let app_state = Arc::new(AppState::new_default().expect("failed to initialize LiteAuth vault"));

    let (cmd_tx, cmd_rx) = async_channel::unbounded::<DesktopCommand>();
    let tray = Rc::new(start_system_tray(Arc::clone(&app_state), cmd_tx.clone()));
    let tray_available = tray.is_available();

    let initial_hotkey = app_state
        .get_vault_status()
        .map(|s| s.settings.global_hotkey)
        .unwrap_or_else(|_| "Ctrl+Shift+A".to_string());
    let hotkey_controller = GlobalHotkeyController::new(&initial_hotkey, cmd_tx);

    gpui_platform::application()
        .with_quit_mode(quit_mode_for_tray(tray_available))
        .with_assets(LiteAuthAssets)
        .run(move |cx: &mut App| {
            actions::bind_keys(cx);
            register_exit_cleanup(cx, Arc::clone(&app_state));

            let controller = cx.new(|cx| AppController::new(Arc::clone(&app_state), cx));
            cx.set_global(GlobalAppController(controller.clone()));

            let status = controller.read(cx).status().clone();
            sync_autostart(status.settings.autostart, status.portable_mode);

            let coordinator = Rc::new(RefCell::new(WindowCoordinator {
                main_window: None,
                main_window_id: None,
                opening_main: false,
                quick_popup: None,
                quick_popup_id: None,
                opening_popup: false,
                cancel_opening_popup: false,
                hotkey_controller,
                quitting: false,
            }));

            // Subscribe to AppController events (always drop RefCell borrows before window updates!)
            {
                let coord = Rc::clone(&coordinator);
                let ctrl = controller.clone();
                let state_for_events = Arc::clone(&app_state);
                cx.subscribe(
                    &controller,
                    move |_ctrl, event: &AppEvent, cx| match event {
                        AppEvent::SettingsChanged(settings) => {
                            let portable = ctrl.read(cx).status().portable_mode;
                            sync_autostart(settings.autostart, portable);
                            let (main_handle, popup_handle) = {
                                let mut c = coord.borrow_mut();
                                c.hotkey_controller.update_hotkey(&settings.global_hotkey);
                                (c.main_window, c.quick_popup)
                            };
                            if let Some(handle) = main_handle {
                                let anti_cap = settings.anti_screen_capture;
                                let aot = settings.always_on_top;
                                let _ = handle.update(cx, |_, window, _| {
                                    apply_display_affinity(window, anti_cap);
                                    apply_always_on_top(window, aot);
                                });
                            }
                            if let Some(handle) = popup_handle {
                                let anti_cap = settings.anti_screen_capture;
                                let _ = handle.update(cx, |_, window, _| {
                                    apply_display_affinity(window, anti_cap);
                                });
                            }
                        }
                        AppEvent::AlwaysOnTopChanged(enabled) => {
                            let main_handle = coord.borrow().main_window;
                            if let Some(handle) = main_handle {
                                let enabled = *enabled;
                                let _ = handle.update(cx, |_, window, _| {
                                    apply_always_on_top(window, enabled);
                                });
                            }
                        }
                        AppEvent::RequestShowMainWindow => {
                            close_quick_popup(&coord, &ctrl, cx);
                            open_or_focus_main_window(&coord, &ctrl, &state_for_events, cx);
                        }
                        AppEvent::RequestHideQuickPopup => {
                            close_quick_popup(&coord, &ctrl, cx);
                        }
                        AppEvent::RequestQuitApp => {
                            quit_cleanly(&coord, &state_for_events, cx);
                        }
                        _ => {}
                    },
                )
                .detach();
            }

            // Bridge tray & global hotkey commands into GPUI's foreground executor
            {
                let coord = Rc::clone(&coordinator);
                let ctrl = controller.clone();
                let state_cmd = Arc::clone(&app_state);
                let tray_cmd = Rc::clone(&tray);
                cx.spawn(async move |cx| {
                    while let Ok(cmd) = cmd_rx.recv().await {
                        let coord = Rc::clone(&coord);
                        let ctrl = ctrl.clone();
                        let state_cmd = Arc::clone(&state_cmd);
                        let tray_cmd = Rc::clone(&tray_cmd);
                        cx.update(move |cx| match cmd {
                            DesktopCommand::ToggleMainWindow => {
                                close_quick_popup(&coord, &ctrl, cx);
                                let existing = {
                                    let mut c = coord.borrow_mut();
                                    let h = c.main_window.take();
                                    if h.is_some() {
                                        c.main_window_id = None;
                                    }
                                    h
                                };
                                if let Some(handle) = existing {
                                    let _ = handle.update(cx, |_, window, cx| {
                                        if let Some(geo) = capture_window_geometry(window, cx) {
                                            state_cmd.save_main_window_geometry(geo);
                                        }
                                        window.remove_window();
                                    });
                                    ctrl.update(cx, |c, cx| c.set_main_visible(false, cx));
                                } else {
                                    open_or_focus_main_window(&coord, &ctrl, &state_cmd, cx);
                                }
                            }
                            DesktopCommand::ShowMainWindow => {
                                close_quick_popup(&coord, &ctrl, cx);
                                open_or_focus_main_window(&coord, &ctrl, &state_cmd, cx);
                            }
                            DesktopCommand::ToggleQuickPopup { anchor, cursor } => {
                                toggle_quick_popup(&coord, &ctrl, &state_cmd, anchor, cursor, cx);
                            }
                            DesktopCommand::TrayUnavailable => {
                                handle_tray_unavailable(
                                    tray_cmd.is_available(),
                                    &coord,
                                    &ctrl,
                                    &state_cmd,
                                    cx,
                                );
                            }
                            DesktopCommand::QuitApp => {
                                quit_cleanly(&coord, &state_cmd, cx);
                            }
                        });
                    }
                })
                .detach();
            }

            // Reconcile OS-closed windows (e.g. Alt+F4 or WM close) so handles & clock stay accurate
            {
                let coord = Rc::clone(&coordinator);
                let ctrl = controller.clone();
                cx.on_window_closed(move |cx, window_id| {
                    // Recheck before GPUI decides whether the last window should end the process.
                    cx.set_quit_mode(quit_mode_for_tray(tray.is_available()));
                    let (cleared_main, cleared_popup) = {
                        let mut c = coord.borrow_mut();
                        let mut cm = false;
                        let mut cp = false;
                        if c.main_window_id == Some(window_id) {
                            c.main_window = None;
                            c.main_window_id = None;
                            cm = true;
                        }
                        if c.quick_popup_id == Some(window_id) {
                            c.quick_popup = None;
                            c.quick_popup_id = None;
                            cp = true;
                        }
                        (cm, cp)
                    };
                    if cleared_main {
                        ctrl.update(cx, |c, cx| c.set_main_visible(false, cx));
                    }
                    if cleared_popup {
                        ctrl.update(cx, |c, cx| c.set_popup_visible(false, cx));
                    }
                })
                .detach();
            }

            if silent_launch && tray_available {
                controller.update(cx, |c, cx| c.set_main_visible(false, cx));
            } else {
                open_or_focus_main_window(&coordinator, &controller, &app_state, cx);
            }
        });
}

fn handle_tray_unavailable(
    tray_available: bool,
    coord: &Rc<RefCell<WindowCoordinator>>,
    controller: &Entity<AppController>,
    app_state: &Arc<AppState>,
    cx: &mut App,
) {
    let should_open = {
        let c = coord.borrow();
        !tray_available && !c.quitting && c.main_window.is_none() && !c.opening_main
    };
    if should_open {
        // Keep an existing popup alive until the main window has finished opening.
        open_or_focus_main_window(coord, controller, app_state, cx);
    }
}

fn open_or_focus_main_window(
    coord: &Rc<RefCell<WindowCoordinator>>,
    controller: &Entity<AppController>,
    app_state: &Arc<AppState>,
    cx: &mut App,
) {
    // Enforce idle lock BEFORE creating or activating MainWindow so stale accounts never flash
    if app_state.check_and_enforce_idle_lock() || app_state.take_pending_lock_broadcast() {
        controller.update(cx, |c, cx| c.sync_vault_state(cx));
    }

    let (existing_handle, already_opening) = {
        let c = coord.borrow();
        (c.main_window, c.opening_main)
    };
    if let Some(handle) = existing_handle {
        let activated = handle
            .update(cx, |_, window, _| {
                window.activate_window();
            })
            .is_ok();
        if activated {
            controller.update(cx, |c, cx| c.set_main_visible(true, cx));
            return;
        }
        let mut c = coord.borrow_mut();
        c.main_window = None;
        c.main_window_id = None;
    }
    if already_opening {
        return;
    }

    coord.borrow_mut().opening_main = true;
    let saved_geo = app_state.get_prefs().main_window;
    let bounds = resolve_main_window_bounds(saved_geo, cx);
    let settings = controller.read(cx).settings().clone();
    let ctrl = controller.clone();
    let coord_close = Rc::clone(coord);
    let state_close = Arc::clone(app_state);
    let ctrl_close = controller.clone();

    let options = WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(MAIN_MIN_WIDTH as f32), px(MAIN_MIN_HEIGHT as f32))),
        titlebar: Some(TitlebarOptions {
            title: Some("LiteAuth".into()),
            ..Default::default()
        }),
        focus: true,
        show: true,
        kind: WindowKind::Normal,
        is_resizable: true,
        is_minimizable: true,
        app_id: Some("liteauth".to_string()),
        ..Default::default()
    };

    let open_task = cx.open_window(options, move |window, cx| {
        apply_display_affinity(window, settings.anti_screen_capture);
        apply_always_on_top(window, settings.always_on_top);

        let state_bounds = Arc::clone(&state_close);
        window.on_window_should_close(cx, move |window, cx| {
            if let Some(geo) = capture_window_geometry(window, cx) {
                state_bounds.save_main_window_geometry(geo);
            } else {
                state_bounds.flush_prefs();
            }
            {
                let mut c = coord_close.borrow_mut();
                c.main_window = None;
                c.main_window_id = None;
            }
            ctrl_close.update(cx, |c, cx| c.set_main_visible(false, cx));
            if !state_bounds.get_prefs().close_to_tray {
                quit_cleanly(&coord_close, &state_bounds, cx);
            }
            true
        });

        cx.new(|cx| MainWindow::new(ctrl, window, cx))
    });

    let coord_opened = Rc::clone(coord);
    let ctrl_opened = controller.clone();
    cx.spawn(async move |cx| {
        let opened = open_task.await;
        cx.update(move |cx| {
            coord_opened.borrow_mut().opening_main = false;
            if let Ok(handle) = opened {
                let win_id = handle.window_id();
                {
                    let mut c = coord_opened.borrow_mut();
                    c.main_window = Some(handle);
                    c.main_window_id = Some(win_id);
                }
                ctrl_opened.update(cx, |c, cx| c.set_main_visible(true, cx));
                cx.activate(true);
            }
        });
    })
    .detach();
}

fn close_quick_popup(
    coord: &Rc<RefCell<WindowCoordinator>>,
    controller: &Entity<AppController>,
    cx: &mut App,
) {
    let existing = {
        let mut c = coord.borrow_mut();
        if c.opening_popup {
            c.cancel_opening_popup = true;
        }
        c.quick_popup_id = None;
        c.quick_popup.take()
    };
    if let Some(handle) = existing {
        let _ = handle.update(cx, |popup, window, cx| {
            popup.reset_sensitive_state(cx);
            window.remove_window();
        });
    }
    controller.update(cx, |c, cx| c.set_popup_visible(false, cx));
}

fn toggle_quick_popup(
    coord: &Rc<RefCell<WindowCoordinator>>,
    controller: &Entity<AppController>,
    app_state: &Arc<AppState>,
    anchor: RectI32,
    cursor: (i32, i32),
    cx: &mut App,
) {
    let (has_popup, is_opening) = {
        let c = coord.borrow();
        (c.quick_popup.is_some(), c.opening_popup)
    };
    if has_popup || is_opening {
        close_quick_popup(coord, controller, cx);
        return;
    }

    if app_state.was_popup_recently_blur_hidden(Duration::from_millis(BLUR_TOGGLE_DEBOUNCE_MS)) {
        return;
    }

    // Enforce idle lock BEFORE rendering popup so stale unlocked accounts never flash
    if app_state.check_and_enforce_idle_lock() || app_state.take_pending_lock_broadcast() {
        controller.update(cx, |c, cx| c.sync_vault_state(cx));
    }

    {
        let mut c = coord.borrow_mut();
        c.opening_popup = true;
        c.cancel_opening_popup = false;
    }

    let bounds = resolve_quick_popup_bounds(anchor, cursor, cx);
    let settings = controller.read(cx).settings().clone();
    let ctrl = controller.clone();

    let options = WindowOptions {
        window_bounds: Some(bounds),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        is_resizable: false,
        is_minimizable: false,
        app_id: Some("liteauth-popup".to_string()),
        ..Default::default()
    };

    let open_task = cx.open_window(options, move |window, cx| {
        apply_display_affinity(window, settings.anti_screen_capture);
        apply_always_on_top(window, true);
        cx.new(|cx| QuickPopupWindow::new(ctrl, window, cx))
    });

    let coord_opened = Rc::clone(coord);
    let ctrl_opened = controller.clone();
    cx.spawn(async move |cx| {
        let opened = open_task.await;
        cx.update(move |cx| {
            let cancelled = {
                let mut c = coord_opened.borrow_mut();
                c.opening_popup = false;
                let was_cancelled = c.cancel_opening_popup;
                c.cancel_opening_popup = false;
                was_cancelled
            };
            if let Ok(handle) = opened {
                if cancelled {
                    let _ = handle.update(cx, |popup, window, cx| {
                        popup.reset_sensitive_state(cx);
                        window.remove_window();
                    });
                    return;
                }
                let win_id = handle.window_id();
                {
                    let mut c = coord_opened.borrow_mut();
                    c.quick_popup = Some(handle);
                    c.quick_popup_id = Some(win_id);
                }
                ctrl_opened.update(cx, |c, cx| c.set_popup_visible(true, cx));
                cx.activate(true);
            }
        });
    })
    .detach();
}

fn quit_cleanly(coord: &Rc<RefCell<WindowCoordinator>>, app_state: &Arc<AppState>, cx: &mut App) {
    let main_handle = {
        let mut c = coord.borrow_mut();
        c.quitting = true;
        c.main_window_id = None;
        c.quick_popup_id = None;
        c.quick_popup = None;
        c.main_window.take()
    };
    if let Some(handle) = main_handle {
        let _ = handle.update(cx, |_, window, cx| {
            if let Some(geo) = capture_window_geometry(window, cx) {
                app_state.save_main_window_geometry(geo);
            }
        });
    }
    cx.quit();
}

// Both explicit quit and the last-window fallback must clear sensitive state.
fn register_exit_cleanup(cx: &App, state: Arc<AppState>) {
    cx.on_app_quit(move |_| {
        state.flush_prefs();
        if state.lock_vault().is_err() {
            eprintln!("Failed to lock vault on exit");
        }
        if state.clear_clipboard_if_sensitive().is_err() {
            eprintln!("Failed to clear sensitive clipboard on exit");
        }
        std::future::ready(())
    })
    .detach();
}
