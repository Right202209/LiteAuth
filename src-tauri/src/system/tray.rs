use std::time::Duration;

use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Position, Rect, Runtime};

use crate::commands::AppState;
use crate::system::window_geometry::{
    compute_quick_popup_position, is_valid_window_geometry, resolve_main_window_geometry_dpi,
    MonitorWorkArea, RectI32, WindowGeometry,
};

pub const TRAY_ID: &str = "liteauth-tray";
pub const MAIN_WINDOW_LABEL: &str = "main";
pub const QUICK_POPUP_LABEL: &str = "quick-popup";

const MAIN_MIN_WIDTH: u32 = 340;
const MAIN_MIN_HEIGHT: u32 = 480;
const MAIN_DEFAULT_WIDTH: u32 = 380;
const MAIN_DEFAULT_HEIGHT: u32 = 640;
const POPUP_DEFAULT_WIDTH: u32 = 344;
const POPUP_DEFAULT_HEIGHT: u32 = 410;
const POPUP_MARGIN_LOGICAL: f64 = 8.0;
const BLUR_TOGGLE_DEBOUNCE_MS: u64 = 250;

/// Initializes the Windows system tray icon.
/// - Right-click (default): toggles the borderless quick-search popup near the tray icon.
/// - Left-click (default): toggles the main window.
/// - When `tray_swap_clicks` is enabled in settings, left-click opens the quick popup and
///   right-click toggles the main window.
pub fn setup_tray<R: Runtime>(app: &tauri::App<R>) -> tauri::Result<()> {
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("LiteAuth — 左键主窗口 / 右键快捷取码")
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button,
                button_state: MouseButtonState::Up,
                position,
                rect,
                ..
            } = event
            {
                let app_handle = tray.app_handle();
                let swap_clicks = app_handle
                    .try_state::<AppState>()
                    .map(|s| s.get_prefs().tray_swap_clicks)
                    .unwrap_or(false);

                let open_popup = match button {
                    MouseButton::Right => !swap_clicks,
                    MouseButton::Left => swap_clicks,
                    _ => false,
                };
                let toggle_main = match button {
                    MouseButton::Left => !swap_clicks,
                    MouseButton::Right => swap_clicks,
                    _ => false,
                };

                if open_popup {
                    toggle_quick_popup(app_handle, rect, position);
                } else if toggle_main {
                    hide_quick_popup(app_handle);
                    toggle_main_window(app_handle);
                }
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    // Linux AppIndicator requires a menu for the tray icon to be visible and interactive.
    #[cfg(target_os = "linux")]
    {
        use tauri::menu::{Menu, MenuItem};
        let show_item = MenuItem::with_id(app, "tray-show-main", "打开主窗口", true, None::<&str>)?;
        let quit_item = MenuItem::with_id(app, "tray-quit", "退出 LiteAuth", true, None::<&str>)?;
        let menu = Menu::with_items(app, &[&show_item, &quit_item])?;
        builder =
            builder
                .menu(&menu)
                .on_menu_event(|app_handle, event| match event.id().as_ref() {
                    "tray-show-main" => show_main_window(app_handle),
                    "tray-quit" => {
                        persist_main_window_geometry(app_handle);
                        if let Some(state) = app_handle.try_state::<AppState>() {
                            let _ = state.lock_vault();
                            let _ = state.clear_clipboard_if_sensitive();
                        }
                        app_handle.exit(0);
                    }
                    _ => {}
                });
    }

    let _tray = builder.build(app)?;
    Ok(())
}

/// Restores saved main window bounds on startup using the target monitor's own DPI scale factor
/// (falling back to centering on the primary monitor if the saved monitor was disconnected).
pub fn restore_main_window_geometry<R: Runtime>(app: &AppHandle<R>) {
    let Some(win) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        return;
    };
    let saved = app
        .try_state::<AppState>()
        .and_then(|s| s.get_prefs().main_window);

    let monitors: Vec<MonitorWorkArea> = win
        .available_monitors()
        .unwrap_or_default()
        .into_iter()
        .map(|m| MonitorWorkArea {
            work_area: work_area_to_rect(m.work_area()),
            scale_factor: m.scale_factor(),
        })
        .collect();
    let primary = win
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| MonitorWorkArea {
            work_area: work_area_to_rect(m.work_area()),
            scale_factor: m.scale_factor(),
        });

    if let Some(resolved) = resolve_main_window_geometry_dpi(
        saved,
        &monitors,
        primary,
        (MAIN_MIN_WIDTH, MAIN_MIN_HEIGHT),
        (MAIN_DEFAULT_WIDTH, MAIN_DEFAULT_HEIGHT),
    ) {
        // Move to the target monitor first so DPI settles before applying inner size
        let _ = win.set_position(PhysicalPosition::new(resolved.x, resolved.y));
        let _ = win.set_size(PhysicalSize::new(resolved.width, resolved.height));
        let _ = win.set_position(PhysicalPosition::new(resolved.x, resolved.y));
    }
}

fn capture_valid_main_window_geometry<R: Runtime>(app: &AppHandle<R>) -> Option<WindowGeometry> {
    let win = app.get_webview_window(MAIN_WINDOW_LABEL)?;
    if win.is_minimized().unwrap_or(false)
        || win.is_maximized().unwrap_or(false)
        || !win.is_visible().unwrap_or(false)
    {
        return None;
    }
    // Use `inner_size()` to match `set_size()` (which sets inner size) so window never grows on restart
    let (Ok(pos), Ok(size)) = (win.outer_position(), win.inner_size()) else {
        return None;
    };
    let geo = WindowGeometry {
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
    };
    let monitors: Vec<RectI32> = win
        .available_monitors()
        .unwrap_or_default()
        .into_iter()
        .map(|m| work_area_to_rect(m.work_area()))
        .collect();
    if !is_valid_window_geometry(geo, &monitors) {
        return None;
    }
    Some(geo)
}

/// Updates cached main window bounds in memory on `Moved`/`Resized` (no synchronous disk fsync).
pub fn cache_main_window_geometry<R: Runtime>(app: &AppHandle<R>) {
    if let (Some(geo), Some(state)) = (
        capture_valid_main_window_geometry(app),
        app.try_state::<AppState>(),
    ) {
        state.cache_main_window_geometry(geo);
    }
}

/// Captures and atomically flushes the main window's current geometry to `prefs.json`
/// (invoked on hide, close, and quit).
pub fn persist_main_window_geometry<R: Runtime>(app: &AppHandle<R>) {
    if let Some(state) = app.try_state::<AppState>() {
        if let Some(geo) = capture_valid_main_window_geometry(app) {
            state.save_main_window_geometry(geo);
        } else {
            state.flush_prefs();
        }
    }
}

pub fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    hide_quick_popup(app);
    if let Some(win) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        let _ = win.emit("main-window-shown", ());
    }
}

pub fn toggle_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(win) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        let visible = win.is_visible().unwrap_or(false);
        let minimized = win.is_minimized().unwrap_or(false);
        if visible && !minimized {
            persist_main_window_geometry(app);
            let _ = win.emit("main-window-hidden", ());
            let _ = win.hide();
        } else {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
            let _ = win.emit("main-window-shown", ());
        }
    }
}

pub fn hide_quick_popup<R: Runtime>(app: &AppHandle<R>) {
    if let Some(popup) = app.get_webview_window(QUICK_POPUP_LABEL) {
        let _ = popup.emit("quick-popup-hidden", ());
        let _ = popup.hide();
    }
}

pub fn toggle_quick_popup<R: Runtime>(
    app: &AppHandle<R>,
    tray_rect: Rect,
    click_pos: PhysicalPosition<f64>,
) {
    let Some(popup) = app.get_webview_window(QUICK_POPUP_LABEL) else {
        return;
    };

    if popup.is_visible().unwrap_or(false) {
        let _ = popup.emit("quick-popup-hidden", ());
        let _ = popup.hide();
        return;
    }

    // Prevent blur-on-mousedown + click-on-mouseup from immediately re-opening the popup
    if let Some(state) = app.try_state::<AppState>() {
        if state.was_popup_recently_blur_hidden(Duration::from_millis(BLUR_TOGGLE_DEBOUNCE_MS)) {
            return;
        }
        // Enforce idle lock BEFORE showing popup so locked state never flashes stale unlocked DOM
        let _ = state.check_and_enforce_idle_lock();
        if state.take_pending_lock_broadcast() {
            let _ = app.emit("vault-locked", ());
        }
    }

    let cursor = (click_pos.x.round() as i32, click_pos.y.round() as i32);

    // Find the monitor containing the click point (fallback to primary monitor)
    let monitors = popup.available_monitors().unwrap_or_default();
    let target_monitor = monitors
        .iter()
        .find(|m| monitor_full_rect(m).contains_point(cursor.0, cursor.1))
        .or_else(|| monitors.first());

    if let Some(monitor) = target_monitor {
        let scale = monitor.scale_factor();
        let work_area = work_area_to_rect(monitor.work_area());
        let monitor_bounds = monitor_full_rect(monitor);
        let anchor = tray_rect_to_physical(&tray_rect, scale);

        // Compute fixed popup physical size using the TARGET monitor's DPI scale factor
        // so moving across heterogeneous-DPI displays never clips off-screen.
        let popup_size = (
            (f64::from(POPUP_DEFAULT_WIDTH) * scale).round() as u32,
            (f64::from(POPUP_DEFAULT_HEIGHT) * scale).round() as u32,
        );

        let margin = (POPUP_MARGIN_LOGICAL * scale).round() as i32;
        let (x, y) = compute_quick_popup_position(
            anchor,
            cursor,
            popup_size,
            work_area,
            monitor_bounds,
            margin,
        );
        let _ = popup.set_position(PhysicalPosition::new(x, y));
    }

    let _ = popup.emit("quick-popup-opened", ());
    let _ = popup.show();
    let _ = popup.set_focus();
}

fn work_area_to_rect(area: &tauri::PhysicalRect<i32, u32>) -> RectI32 {
    RectI32::new(
        area.position.x,
        area.position.y,
        area.size.width,
        area.size.height,
    )
}

fn monitor_full_rect(monitor: &tauri::Monitor) -> RectI32 {
    let pos = monitor.position();
    let size = monitor.size();
    RectI32::new(pos.x, pos.y, size.width, size.height)
}

fn tray_rect_to_physical(rect: &Rect, scale: f64) -> RectI32 {
    let (x, y) = match rect.position {
        Position::Physical(p) => (p.x, p.y),
        Position::Logical(l) => ((l.x * scale).round() as i32, (l.y * scale).round() as i32),
    };
    let (w, h) = match rect.size {
        tauri::Size::Physical(s) => (s.width, s.height),
        tauri::Size::Logical(l) => (
            (l.width * scale).round().max(0.0) as u32,
            (l.height * scale).round().max(0.0) as u32,
        ),
    };
    RectI32::new(x, y, w, h)
}
