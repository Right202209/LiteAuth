#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    px, size, App, AppContext, Entity, TitlebarOptions, WindowHandle, WindowKind, WindowOptions,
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

const BLUR_TOGGLE_DEBOUNCE_MS: u64 = 250;

struct WindowCoordinator {
    main_window: Option<WindowHandle<MainWindow>>,
    quick_popup: Option<WindowHandle<QuickPopupWindow>>,
    hotkey_controller: GlobalHotkeyController,
    quitting: bool,
}

fn main() {
    let silent_launch = has_silent_flag(std::env::args());
    let app_state = Arc::new(AppState::new_default().expect("failed to initialize LiteAuth vault"));

    let (cmd_tx, cmd_rx) = async_channel::unbounded::<DesktopCommand>();
    let _tray_handle = start_system_tray(Arc::clone(&app_state), cmd_tx.clone());

    let initial_hotkey = app_state
        .get_vault_status()
        .map(|s| s.settings.global_hotkey)
        .unwrap_or_else(|_| "Ctrl+Shift+A".to_string());
    let hotkey_controller = GlobalHotkeyController::new(&initial_hotkey, cmd_tx);

    gpui_platform::application()
        .with_assets(LiteAuthAssets)
        .run(move |cx: &mut App| {
            actions::bind_keys(cx);

            let controller = cx.new(|cx| AppController::new(Arc::clone(&app_state), cx));
            cx.set_global(GlobalAppController(controller.clone()));

            let status = controller.read(cx).status().clone();
            sync_autostart(status.settings.autostart, status.portable_mode);

            let coordinator = Rc::new(RefCell::new(WindowCoordinator {
                main_window: None,
                quick_popup: None,
                hotkey_controller,
                quitting: false,
            }));

            // Subscribe to AppController events (settings, always-on-top, popup actions, quit)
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
                            coord
                                .borrow_mut()
                                .hotkey_controller
                                .update_hotkey(&settings.global_hotkey);
                            if let Some(handle) = coord.borrow().main_window {
                                let anti_cap = settings.anti_screen_capture;
                                let aot = settings.always_on_top;
                                let _ = handle.update(cx, |_, window, _| {
                                    apply_display_affinity(window, anti_cap);
                                    apply_always_on_top(window, aot);
                                });
                            }
                            if let Some(handle) = coord.borrow().quick_popup {
                                let anti_cap = settings.anti_screen_capture;
                                let _ = handle.update(cx, |_, window, _| {
                                    apply_display_affinity(window, anti_cap);
                                });
                            }
                        }
                        AppEvent::AlwaysOnTopChanged(enabled) => {
                            if let Some(handle) = coord.borrow().main_window {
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
                cx.spawn(async move |cx| {
                    while let Ok(cmd) = cmd_rx.recv().await {
                        let coord = Rc::clone(&coord);
                        let ctrl = ctrl.clone();
                        let state_cmd = Arc::clone(&state_cmd);
                        cx.update(move |cx| match cmd {
                            DesktopCommand::ToggleMainWindow => {
                                close_quick_popup(&coord, &ctrl, cx);
                                if let Some(handle) = coord.borrow_mut().main_window.take() {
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
                            DesktopCommand::QuitApp => {
                                quit_cleanly(&coord, &state_cmd, cx);
                            }
                        });
                    }
                })
                .detach();
            }

            // Keep app alive in tray when all windows close if `close_to_tray` is enabled
            {
                let coord = Rc::clone(&coordinator);
                let state_close = Arc::clone(&app_state);
                cx.on_window_closed(move |cx, _window_id| {
                    if coord.borrow().quitting {
                        return;
                    }
                    if cx.windows().is_empty() && !state_close.get_prefs().close_to_tray {
                        quit_cleanly(&coord, &state_close, cx);
                    }
                })
                .detach();
            }

            if silent_launch {
                controller.update(cx, |c, cx| c.set_main_visible(false, cx));
            } else {
                open_or_focus_main_window(&coordinator, &controller, &app_state, cx);
            }
        });
}

fn open_or_focus_main_window(
    coord: &Rc<RefCell<WindowCoordinator>>,
    controller: &Entity<AppController>,
    app_state: &Arc<AppState>,
    cx: &mut App,
) {
    if let Some(handle) = coord.borrow().main_window {
        let activated = handle
            .update(cx, |_, window, _| {
                window.activate_window();
            })
            .is_ok();
        if activated {
            controller.update(cx, |c, cx| c.set_main_visible(true, cx));
            return;
        }
        coord.borrow_mut().main_window = None;
    }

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
            coord_close.borrow_mut().main_window = None;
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
        if let Ok(handle) = open_task.await {
            cx.update(move |cx| {
                coord_opened.borrow_mut().main_window = Some(handle);
                ctrl_opened.update(cx, |c, cx| c.set_main_visible(true, cx));
                cx.activate(true);
            });
        }
    })
    .detach();
}

fn close_quick_popup(
    coord: &Rc<RefCell<WindowCoordinator>>,
    controller: &Entity<AppController>,
    cx: &mut App,
) {
    if let Some(handle) = coord.borrow_mut().quick_popup.take() {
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
    if coord.borrow().quick_popup.is_some() {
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
        if let Ok(handle) = open_task.await {
            cx.update(move |cx| {
                coord_opened.borrow_mut().quick_popup = Some(handle);
                ctrl_opened.update(cx, |c, cx| c.set_popup_visible(true, cx));
                cx.activate(true);
            });
        }
    })
    .detach();
}

fn quit_cleanly(coord: &Rc<RefCell<WindowCoordinator>>, app_state: &Arc<AppState>, cx: &mut App) {
    {
        let mut c = coord.borrow_mut();
        c.quitting = true;
        if let Some(handle) = c.main_window.take() {
            let _ = handle.update(cx, |_, window, cx| {
                if let Some(geo) = capture_window_geometry(window, cx) {
                    app_state.save_main_window_geometry(geo);
                }
            });
        }
        c.quick_popup = None;
    }
    app_state.flush_prefs();
    let _ = app_state.lock_vault();
    let _ = app_state.clear_clipboard_if_sensitive();
    cx.quit();
}
