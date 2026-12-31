#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_channel::Sender;
use liteauth_core::state::AppState;
use liteauth_core::system::window_geometry::RectI32;

use crate::assets::APP_ICON_32_PNG;

#[cfg(windows)]
const TRAY_TOOLTIP: &str = "LiteAuth — 左键主窗口 / 右键快捷取码";

/// Cross-platform desktop shell commands dispatched from tray icons and global hotkeys.
#[derive(Debug, Clone)]
pub enum DesktopCommand {
    ToggleMainWindow,
    ShowMainWindow,
    ToggleQuickPopup { anchor: RectI32, cursor: (i32, i32) },
    TrayUnavailable,
    QuitApp,
}

/// Handle keeping the OS tray icon alive for the lifetime of the application.
pub struct TrayHandle {
    #[cfg(windows)]
    tray: Option<tray_icon::TrayIcon>,
    #[cfg(target_os = "linux")]
    handle: Option<ksni::blocking::Handle<LinuxTray>>,
    #[cfg(target_os = "linux")]
    watcher_online: Arc<AtomicBool>,
    #[cfg(not(any(windows, target_os = "linux")))]
    _marker: (),
}

impl TrayHandle {
    /// Whether the tray icon is available for reopening the app.
    pub fn is_available(&self) -> bool {
        #[cfg(windows)]
        return self.tray.as_ref().is_some_and(|tray| {
            // The builder can succeed before Explorer accepts the icon.
            tray.set_tooltip(Some(TRAY_TOOLTIP)).is_ok()
        });
        #[cfg(target_os = "linux")]
        return self.watcher_online.load(Ordering::Relaxed)
            && self
                .handle
                .as_ref()
                .is_some_and(|handle| !handle.is_closed());
        #[cfg(not(any(windows, target_os = "linux")))]
        false
    }
}

/// Starts the native system tray icon (Windows `tray-icon`; Linux pure D-Bus `ksni`, zero GTK).
pub fn start_system_tray(state: Arc<AppState>, tx: Sender<DesktopCommand>) -> TrayHandle {
    #[cfg(windows)]
    {
        start_windows_tray(state, tx)
    }
    #[cfg(target_os = "linux")]
    {
        start_linux_tray(state, tx)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (state, tx);
        TrayHandle { _marker: () }
    }
}

fn decode_tray_rgba() -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(APP_ICON_32_PNG).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    Some((w, h, img.into_raw()))
}

#[cfg(windows)]
fn start_windows_tray(state: Arc<AppState>, tx: Sender<DesktopCommand>) -> TrayHandle {
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let mut builder = TrayIconBuilder::new().with_tooltip(TRAY_TOOLTIP);
    if let Some((w, h, rgba)) = decode_tray_rgba() {
        if let Ok(icon) = Icon::from_rgba(rgba, w, h) {
            builder = builder.with_icon(icon);
        }
    }

    let tray = builder.build().ok();
    let receiver = TrayIconEvent::receiver().clone();
    std::thread::spawn(move || {
        while let Ok(event) = receiver.recv() {
            if let TrayIconEvent::Click {
                button,
                button_state: MouseButtonState::Up,
                position,
                rect,
                ..
            } = event
            {
                let swap_clicks = state.get_prefs().tray_swap_clicks;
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
                    let anchor = RectI32::new(
                        rect.position.x.round() as i32,
                        rect.position.y.round() as i32,
                        rect.size.width,
                        rect.size.height,
                    );
                    let cursor = (position.x.round() as i32, position.y.round() as i32);
                    let _ = tx.send_blocking(DesktopCommand::ToggleQuickPopup { anchor, cursor });
                } else if toggle_main {
                    let _ = tx.send_blocking(DesktopCommand::ToggleMainWindow);
                }
            }
        }
    });

    TrayHandle { tray }
}

#[cfg(target_os = "linux")]
struct LinuxTray {
    state: Arc<AppState>,
    tx: Sender<DesktopCommand>,
    icon_pixmap: Vec<ksni::Icon>,
    watcher_online: Arc<AtomicBool>,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for LinuxTray {
    fn id(&self) -> String {
        "liteauth".to_string()
    }

    fn title(&self) -> String {
        "LiteAuth".to_string()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icon_pixmap.clone()
    }

    fn watcher_online(&self) {
        self.watcher_online.store(true, Ordering::Relaxed);
    }

    fn watcher_offline(&self, _reason: ksni::OfflineReason) -> bool {
        if self.watcher_online.swap(false, Ordering::Relaxed) {
            let _ = self.tx.try_send(DesktopCommand::TrayUnavailable);
        }
        // Keep the service running so ksni can re-register when the watcher returns.
        true
    }

    fn activate(&mut self, x: i32, y: i32) {
        if self.state.get_prefs().tray_swap_clicks {
            let _ = self.tx.send_blocking(DesktopCommand::ToggleQuickPopup {
                anchor: RectI32::new(x, y, 24, 24),
                cursor: (x, y),
            });
        } else {
            let _ = self.tx.send_blocking(DesktopCommand::ToggleMainWindow);
        }
    }

    fn secondary_activate(&mut self, x: i32, y: i32) {
        if self.state.get_prefs().tray_swap_clicks {
            let _ = self.tx.send_blocking(DesktopCommand::ToggleMainWindow);
        } else {
            let _ = self.tx.send_blocking(DesktopCommand::ToggleQuickPopup {
                anchor: RectI32::new(x, y, 24, 24),
                cursor: (x, y),
            });
        }
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: "快捷取码浮窗".to_string(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.tx.send_blocking(DesktopCommand::ToggleQuickPopup {
                        anchor: RectI32::new(0, 0, 0, 0),
                        cursor: (0, 0),
                    });
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "打开主窗口".to_string(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.tx.send_blocking(DesktopCommand::ShowMainWindow);
                }),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            StandardItem {
                label: "退出 LiteAuth".to_string(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.tx.send_blocking(DesktopCommand::QuitApp);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

#[cfg(target_os = "linux")]
fn start_linux_tray(state: Arc<AppState>, tx: Sender<DesktopCommand>) -> TrayHandle {
    use ksni::blocking::TrayMethods;

    let icon_pixmap = decode_tray_rgba()
        .map(|(w, h, rgba)| {
            // StatusNotifierItem expects network-byte-order ARGB32 pixels
            let mut argb = Vec::with_capacity(rgba.len());
            for px in rgba.as_chunks::<4>().0 {
                argb.push(px[3]);
                argb.push(px[0]);
                argb.push(px[1]);
                argb.push(px[2]);
            }
            vec![ksni::Icon {
                width: w as i32,
                height: h as i32,
                data: argb,
            }]
        })
        .unwrap_or_default();

    // A successful spawn establishes the initial registration. ksni only sends
    // watcher_online after the watcher disappears and comes back.
    let watcher_online = Arc::new(AtomicBool::new(true));
    let service = LinuxTray {
        state,
        tx,
        icon_pixmap,
        watcher_online: Arc::clone(&watcher_online),
    };
    let handle = service.spawn().ok();
    TrayHandle {
        handle,
        watcher_online,
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn linux_tray_tracks_watcher_loss_and_recovery() {
    use ksni::Tray;
    use liteauth_core::system::clipboard::InMemoryClipboardBackend;
    use liteauth_core::vault::{crypto::UnixKeyFileProtector, storage::VaultStorage};

    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new_with_deps(
        VaultStorage::new(dir.path().join("vault.dat")),
        Box::new(UnixKeyFileProtector::new(dir.path().join("device.key"))),
        Default::default(),
        Arc::new(InMemoryClipboardBackend::default()),
    )
    .unwrap();
    let watcher_online = Arc::new(AtomicBool::new(true));
    let (tx, rx) = async_channel::unbounded();
    let tray = LinuxTray {
        state: Arc::new(state),
        tx,
        icon_pixmap: Vec::new(),
        watcher_online: Arc::clone(&watcher_online),
    };
    assert!(tray.watcher_offline(ksni::OfflineReason::No));
    assert!(!watcher_online.load(Ordering::Relaxed));
    assert!(matches!(rx.try_recv(), Ok(DesktopCommand::TrayUnavailable)));
    assert!(tray.watcher_offline(ksni::OfflineReason::No));
    assert!(
        rx.try_recv().is_err(),
        "repeat failures must not flood the UI"
    );
    tray.watcher_online();
    assert!(watcher_online.load(Ordering::Relaxed));
    assert!(tray.watcher_offline(ksni::OfflineReason::No));
    assert!(matches!(rx.try_recv(), Ok(DesktopCommand::TrayUnavailable)));
}
