use super::quit_mode_for_tray;
use gpui::QuitMode;

#[test]
fn tray_keeps_the_app_alive_until_explicit_quit() {
    assert_eq!(quit_mode_for_tray(true), QuitMode::Explicit);
}

#[test]
fn missing_tray_does_not_leave_an_unreachable_process() {
    assert_eq!(quit_mode_for_tray(false), QuitMode::LastWindowClosed);
}

#[cfg(target_os = "linux")]
#[test]
fn last_window_exit_without_a_tray_locks_the_vault() {
    use gpui::{AppContext, Empty, WindowOptions};
    use liteauth_core::state::AppState;
    use liteauth_core::system::clipboard::InMemoryClipboardBackend;
    use liteauth_core::vault::{crypto::UnixKeyFileProtector, storage::VaultStorage};
    use std::sync::Arc;

    let dir = tempfile::tempdir().unwrap();
    let state = Arc::new(
        AppState::new_with_deps(
            VaultStorage::new(dir.path().join("vault.dat")),
            Box::new(UnixKeyFileProtector::new(dir.path().join("device.key"))),
            Default::default(),
            Arc::new(InMemoryClipboardBackend::default()),
        )
        .unwrap(),
    );
    assert!(state.get_vault_status().unwrap().unlocked);
    let app_state = Arc::clone(&state);
    gpui_platform::headless()
        .with_quit_mode(quit_mode_for_tray(false))
        .run(move |cx| {
            super::register_exit_cleanup(cx, app_state);
            cx.spawn(async move |cx| {
                let window = cx
                    .open_window(WindowOptions::default(), |_, cx| cx.new(|_| Empty))
                    .await
                    .expect("open main window");
                window
                    .update(cx, |_, window, _| window.remove_window())
                    .expect("close last window");
            })
            .detach();
        });
    assert!(!state.get_vault_status().unwrap().unlocked);
}

// GPUI's TestPlatform ignores quit(). Exercise the Linux event loop without a display.
#[cfg(target_os = "linux")]
#[test]
fn closing_the_last_window_allows_reopening_from_the_tray() {
    use gpui::{AppContext, Empty, WindowOptions};
    use std::{cell::Cell, rc::Rc, time::Duration};

    let reopened = Rc::new(Cell::new(false));
    let completed = Rc::clone(&reopened);
    gpui_platform::headless()
        .with_quit_mode(quit_mode_for_tray(true))
        .run(move |cx| {
            cx.spawn(async move |cx| {
                let open = |cx: &gpui::AsyncApp| {
                    cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| Empty))
                };
                let first = open(cx).await.expect("open first window");
                first
                    .update(cx, |_, window, _| window.remove_window())
                    .expect("close last window");
                assert!(cx.update(|cx| cx.windows().is_empty()));
                // Give the platform a turn to honor a pending automatic quit.
                cx.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
                let second = open(cx).await.expect("reopen window");
                completed.set(first.window_id() != second.window_id());
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    assert!(
        reopened.get(),
        "closing the last window stopped the event loop"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn tray_loss_reopens_the_main_window_and_ignores_stale_or_duplicate_events() {
    use gpui::{AppContext, Empty, WindowOptions};
    use liteauth_core::state::AppState;
    use liteauth_core::system::clipboard::InMemoryClipboardBackend;
    use liteauth_core::vault::{crypto::UnixKeyFileProtector, storage::VaultStorage};
    use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

    let dir = tempfile::tempdir().unwrap();
    let state = Arc::new(
        AppState::new_with_deps(
            VaultStorage::new(dir.path().join("vault.dat")),
            Box::new(UnixKeyFileProtector::new(dir.path().join("device.key"))),
            Default::default(),
            Arc::new(InMemoryClipboardBackend::default()),
        )
        .unwrap(),
    );
    state.lock_vault().unwrap();
    let completed = Rc::new(Cell::new(false));
    let result = Rc::clone(&completed);
    gpui_platform::headless()
        .with_quit_mode(quit_mode_for_tray(true))
        .with_assets(super::LiteAuthAssets)
        .run(move |cx| {
            let controller = cx.new(|cx| super::AppController::new(Arc::clone(&state), cx));
            let coordinator = Rc::new(std::cell::RefCell::new(super::WindowCoordinator {
                main_window: None,
                main_window_id: None,
                opening_main: false,
                quick_popup: None,
                quick_popup_id: None,
                opening_popup: false,
                cancel_opening_popup: false,
                hotkey_controller: super::GlobalHotkeyController::new(
                    "",
                    async_channel::unbounded().0,
                ),
                quitting: false,
            }));
            cx.spawn(async move |cx| {
                let first = cx
                    .open_window(WindowOptions::default(), |_, cx| cx.new(|_| Empty))
                    .await
                    .unwrap();
                first
                    .update(cx, |_, window, _| window.remove_window())
                    .unwrap();
                cx.update(|cx| controller.update(cx, |c, cx| c.set_main_visible(false, cx)));
                assert!(cx.update(|cx| cx.windows().is_empty()));

                // A queued loss must not reopen after the watcher recovered or quit was requested.
                cx.update(|cx| {
                    super::handle_tray_unavailable(true, &coordinator, &controller, &state, cx);
                    coordinator.borrow_mut().quitting = true;
                    super::handle_tray_unavailable(false, &coordinator, &controller, &state, cx);
                    coordinator.borrow_mut().quitting = false;
                    assert!(cx.windows().is_empty());
                    super::handle_tray_unavailable(false, &coordinator, &controller, &state, cx);
                    super::handle_tray_unavailable(false, &coordinator, &controller, &state, cx);
                });
                for _ in 0..100 {
                    if coordinator.borrow().main_window.is_some() {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(10))
                        .await;
                }
                let reopened = coordinator
                    .borrow()
                    .main_window
                    .expect("tray loss must reopen main");
                cx.update(|cx| {
                    assert_eq!(cx.windows().len(), 1, "duplicate loss opened extra windows");
                    assert!(!controller.read(cx).status().unlocked);
                    assert!(controller.read(cx).accounts().is_empty());
                    super::handle_tray_unavailable(false, &coordinator, &controller, &state, cx);
                    assert_eq!(
                        coordinator.borrow().main_window.unwrap().window_id(),
                        reopened.window_id()
                    );
                    result.set(true);
                    super::quit_cleanly(&coordinator, &state, cx);
                    super::handle_tray_unavailable(false, &coordinator, &controller, &state, cx);
                    assert!(!coordinator.borrow().opening_main);
                });
            })
            .detach();
        });
    assert!(
        completed.get(),
        "event loop exited before tray loss recovery"
    );
}
