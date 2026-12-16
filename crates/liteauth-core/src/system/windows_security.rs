use crate::error::Result;

/// Enables or disables Windows screen capture protection (`SetWindowDisplayAffinity`).
/// Uses `WDA_EXCLUDEFROMCAPTURE` (Windows 10 2004+), falling back to `WDA_MONITOR` on older Windows 10 builds.
#[cfg(windows)]
pub fn set_window_display_affinity(hwnd: isize, exclude_from_capture: bool) -> Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_MONITOR, WDA_NONE,
    };

    // SAFETY: `hwnd` is provided directly by the active native GPUI window handle.
    if !exclude_from_capture {
        let ok = unsafe { SetWindowDisplayAffinity(hwnd as _, WDA_NONE) };
        if ok == 0 {
            return Err(crate::error::LiteAuthError::SystemError(
                "SetWindowDisplayAffinity(WDA_NONE) failed".into(),
            ));
        }
        return Ok(());
    }

    let ok = unsafe { SetWindowDisplayAffinity(hwnd as _, WDA_EXCLUDEFROMCAPTURE) };
    if ok != 0 {
        return Ok(());
    }

    // Fallback for Windows 10 1903/1909 where WDA_EXCLUDEFROMCAPTURE is unsupported
    let fallback_ok = unsafe { SetWindowDisplayAffinity(hwnd as _, WDA_MONITOR) };
    if fallback_ok == 0 {
        return Err(crate::error::LiteAuthError::SystemError(
            "SetWindowDisplayAffinity failed".into(),
        ));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set_window_display_affinity(_hwnd: isize, _exclude_from_capture: bool) -> Result<()> {
    Ok(())
}

/// Checks whether the Windows interactive workstation is currently locked (e.g., via Win+L)
/// by probing `OpenInputDesktop`. When locked, the input desktop switches to Winlogon and
/// `OpenInputDesktop` returns NULL for normal user processes.
#[cfg(windows)]
pub fn is_windows_workstation_locked() -> bool {
    use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop};

    // SAFETY: Standard Win32 user32 probe; closes valid desktop handle immediately.
    unsafe {
        let hdesk = OpenInputDesktop(0, 0, 0x0100 /* DESKTOP_SWITCHDESKTOP */);
        if hdesk.is_null() {
            true
        } else {
            CloseDesktop(hdesk);
            false
        }
    }
}

#[cfg(not(windows))]
pub fn is_windows_workstation_locked() -> bool {
    false
}
