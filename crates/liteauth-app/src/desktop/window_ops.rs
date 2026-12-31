use gpui::{point, px, size, App, Bounds, Window, WindowBounds};
use liteauth_core::system::window_geometry::{
    compute_quick_popup_position, is_valid_window_geometry, resolve_main_window_geometry_dpi,
    MonitorWorkArea, RectI32, WindowGeometry,
};

pub const MAIN_MIN_WIDTH: u32 = 340;
pub const MAIN_MIN_HEIGHT: u32 = 480;
pub const MAIN_DEFAULT_WIDTH: u32 = 380;
pub const MAIN_DEFAULT_HEIGHT: u32 = 640;
pub const POPUP_DEFAULT_WIDTH: u32 = 344;
pub const POPUP_DEFAULT_HEIGHT: u32 = 410;
const POPUP_MARGIN_LOGICAL: f64 = 8.0;

/// Resolves startup `WindowBounds` for the main window from saved `prefs.json` geometry
/// using GPUI's display list and DPI-aware fallback logic.
pub fn resolve_main_window_bounds(saved: Option<WindowGeometry>, cx: &App) -> WindowBounds {
    let displays = cx.displays();
    let monitors: Vec<MonitorWorkArea> = displays
        .iter()
        .map(|d| {
            let b = d.visible_bounds();
            MonitorWorkArea {
                work_area: RectI32::new(
                    f32::from(b.origin.x).round() as i32,
                    f32::from(b.origin.y).round() as i32,
                    f32::from(b.size.width).round().max(1.0) as u32,
                    f32::from(b.size.height).round().max(1.0) as u32,
                ),
                scale_factor: 1.0,
            }
        })
        .collect();
    let primary = cx.primary_display().map(|d| {
        let b = d.visible_bounds();
        MonitorWorkArea {
            work_area: RectI32::new(
                f32::from(b.origin.x).round() as i32,
                f32::from(b.origin.y).round() as i32,
                f32::from(b.size.width).round().max(1.0) as u32,
                f32::from(b.size.height).round().max(1.0) as u32,
            ),
            scale_factor: 1.0,
        }
    });

    if let Some(resolved) = resolve_main_window_geometry_dpi(
        saved,
        &monitors,
        primary,
        (MAIN_MIN_WIDTH, MAIN_MIN_HEIGHT),
        (MAIN_DEFAULT_WIDTH, MAIN_DEFAULT_HEIGHT),
    ) {
        return WindowBounds::Windowed(Bounds::new(
            point(px(resolved.x as f32), px(resolved.y as f32)),
            size(px(resolved.width as f32), px(resolved.height as f32)),
        ));
    }

    WindowBounds::Windowed(Bounds::centered(
        None,
        size(
            px(MAIN_DEFAULT_WIDTH as f32),
            px(MAIN_DEFAULT_HEIGHT as f32),
        ),
        cx,
    ))
}

/// Computes bounded `WindowBounds` for the 344×410 quick-search popup near a tray click.
/// On Windows, `tray-icon` reports physical pixels while GPUI `PlatformDisplay` bounds are logical,
/// so coordinates are normalized by the active desktop DPI scale factor first.
pub fn resolve_quick_popup_bounds(anchor: RectI32, cursor: (i32, i32), cx: &App) -> WindowBounds {
    let (anchor, cursor) = normalize_tray_coords_to_logical(anchor, cursor);
    let displays = cx.displays();
    let target = displays
        .iter()
        .find(|d| {
            let b = d.bounds();
            let rect = RectI32::new(
                f32::from(b.origin.x).round() as i32,
                f32::from(b.origin.y).round() as i32,
                f32::from(b.size.width).round().max(1.0) as u32,
                f32::from(b.size.height).round().max(1.0) as u32,
            );
            rect.contains_point(cursor.0, cursor.1)
        })
        .or_else(|| displays.first());

    if let Some(display) = target {
        let vis = display.visible_bounds();
        let full = display.bounds();
        let work_area = RectI32::new(
            f32::from(vis.origin.x).round() as i32,
            f32::from(vis.origin.y).round() as i32,
            f32::from(vis.size.width).round().max(1.0) as u32,
            f32::from(vis.size.height).round().max(1.0) as u32,
        );
        let monitor_bounds = RectI32::new(
            f32::from(full.origin.x).round() as i32,
            f32::from(full.origin.y).round() as i32,
            f32::from(full.size.width).round().max(1.0) as u32,
            f32::from(full.size.height).round().max(1.0) as u32,
        );
        let (x, y) = compute_quick_popup_position(
            anchor,
            cursor,
            (POPUP_DEFAULT_WIDTH, POPUP_DEFAULT_HEIGHT),
            work_area,
            monitor_bounds,
            POPUP_MARGIN_LOGICAL as i32,
        );
        return WindowBounds::Windowed(Bounds::new(
            point(px(x as f32), px(y as f32)),
            size(
                px(POPUP_DEFAULT_WIDTH as f32),
                px(POPUP_DEFAULT_HEIGHT as f32),
            ),
        ));
    }

    WindowBounds::Windowed(Bounds::centered(
        None,
        size(
            px(POPUP_DEFAULT_WIDTH as f32),
            px(POPUP_DEFAULT_HEIGHT as f32),
        ),
        cx,
    ))
}

/// Extracts current main window bounds into a validated `WindowGeometry`.
pub fn capture_window_geometry(window: &Window, cx: &App) -> Option<WindowGeometry> {
    let bounds = window.bounds();
    let geo = WindowGeometry {
        x: f32::from(bounds.origin.x).round() as i32,
        y: f32::from(bounds.origin.y).round() as i32,
        width: f32::from(bounds.size.width).round().max(0.0) as u32,
        height: f32::from(bounds.size.height).round().max(0.0) as u32,
    };
    let monitors: Vec<RectI32> = cx
        .displays()
        .iter()
        .map(|d| {
            let b = d.visible_bounds();
            RectI32::new(
                f32::from(b.origin.x).round() as i32,
                f32::from(b.origin.y).round() as i32,
                f32::from(b.size.width).round().max(1.0) as u32,
                f32::from(b.size.height).round().max(1.0) as u32,
            )
        })
        .collect();
    if is_valid_window_geometry(geo, &monitors) {
        Some(geo)
    } else {
        None
    }
}

/// Applies Windows `SetWindowDisplayAffinity` screen-capture protection to a GPUI window.
pub fn apply_display_affinity(window: &Window, exclude_from_capture: bool) {
    #[cfg(windows)]
    {
        if let Some(hwnd) = extract_win32_hwnd(window) {
            let _ = liteauth_core::system::windows_security::set_window_display_affinity(
                hwnd,
                exclude_from_capture,
            );
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (window, exclude_from_capture);
    }
}

/// Applies Always-on-Top window z-order via Win32 `SetWindowPos` on Windows.
pub fn apply_always_on_top(window: &Window, always_on_top: bool) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        };
        if let Some(hwnd) = extract_win32_hwnd(window) {
            let z_order = if always_on_top {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };
            // SAFETY: `hwnd` is obtained directly from the live GPUI Window handle.
            unsafe {
                let _ = SetWindowPos(
                    hwnd as _,
                    z_order,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (window, always_on_top);
    }
}

pub(crate) fn hide_main_for_snip(window: &Window) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindowVisible, ShowWindow, SW_HIDE};
        let Some(hwnd) = extract_win32_hwnd(window) else {
            return false;
        };
        unsafe {
            ShowWindow(hwnd as _, SW_HIDE);
            IsWindowVisible(hwnd as _) == 0
        }
    }
    #[cfg(not(windows))]
    {
        window.minimize_window();
        true
    }
}

pub(crate) fn restore_main_after_snip(window: &Window) {
    #[cfg(windows)]
    if let Some(hwnd) = extract_win32_hwnd(window) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOW};
        unsafe {
            ShowWindow(hwnd as _, SW_SHOW);
        }
    }
    window.activate_window();
}

#[cfg(windows)]
pub(crate) fn clipboard_sequence_number() -> u32 {
    use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;
    unsafe { GetClipboardSequenceNumber() }
}

#[cfg(windows)]
fn normalize_tray_coords_to_logical(anchor: RectI32, cursor: (i32, i32)) -> (RectI32, (i32, i32)) {
    use windows_sys::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, LOGPIXELSX};

    let scale = unsafe {
        let hdc = GetDC(std::ptr::null_mut());
        if hdc.is_null() {
            1.0
        } else {
            let dpi = GetDeviceCaps(hdc, LOGPIXELSX as i32);
            ReleaseDC(std::ptr::null_mut(), hdc);
            if dpi > 0 {
                f64::from(dpi) / 96.0
            } else {
                1.0
            }
        }
    };

    if (scale - 1.0).abs() < 0.01 {
        return (anchor, cursor);
    }
    let logical_anchor = RectI32::new(
        (f64::from(anchor.x) / scale).round() as i32,
        (f64::from(anchor.y) / scale).round() as i32,
        (f64::from(anchor.width) / scale).round().max(0.0) as u32,
        (f64::from(anchor.height) / scale).round().max(0.0) as u32,
    );
    let logical_cursor = (
        (f64::from(cursor.0) / scale).round() as i32,
        (f64::from(cursor.1) / scale).round() as i32,
    );
    (logical_anchor, logical_cursor)
}

#[cfg(not(windows))]
fn normalize_tray_coords_to_logical(anchor: RectI32, cursor: (i32, i32)) -> (RectI32, (i32, i32)) {
    (anchor, cursor)
}

#[cfg(windows)]
fn extract_win32_hwnd(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
        _ => None,
    }
}
