fn main() {
    let is_windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let has_desktop_runtime = std::env::var_os("CARGO_FEATURE_DESKTOP_RUNTIME").is_some();
    if is_windows || has_desktop_runtime {
        tauri_build::build();
    }
}
