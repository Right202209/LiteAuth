use auto_launch::AutoLaunchBuilder;

/// Synchronizes OS login autostart (`--silent` launch to tray).
/// Strictly a no-op in portable mode so the host machine is never modified.
pub fn sync_autostart(enabled: bool, portable_mode: bool) {
    if portable_mode {
        return;
    }
    let Ok(exe_path) = std::env::current_exe() else {
        return;
    };
    let Some(exe_str) = exe_path.to_str() else {
        return;
    };
    let Ok(auto) = AutoLaunchBuilder::new()
        .set_app_name("LiteAuth")
        .set_app_path(exe_str)
        .set_args(&["--silent"])
        .build()
    else {
        return;
    };

    if enabled {
        let _ = auto.enable();
    } else {
        let _ = auto.disable();
    }
}
