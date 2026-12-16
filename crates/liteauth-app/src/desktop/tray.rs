use std::sync::Arc;

use async_channel::Sender;
use liteauth_core::state::AppState;
use liteauth_core::system::window_geometry::RectI32;

use crate::assets::APP_ICON_32_PNG;

/// Cross-platform desktop shell commands dispatched from tray icons and global hotkeys.
#[derive(Debug, Clone)]
pub enum DesktopCommand {
    ToggleMainWindow,
    ShowMainWindow,
    ToggleQuickPopup { anchor: RectI32, cursor: (i32, i32) },
    QuitApp,
}

/// Handle keeping the OS tray icon alive for the lifetime of the application.
pub struct TrayHandle {
    #[cfg(windows)]
    _tray: Option<tray_icon::TrayIcon>,
    #[cfg(target_os = "linux")]
    _handle: Option<ksni::blocking::Handle<LinuxTray>>,
    #[cfg(not(any(windows, target_os = "linux")))]
    _marker: (),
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

    let mut builder = TrayIconBuilder::new().with_tooltip("LiteAuth — 左键主窗口 / 右键快捷取码");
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
                        rect.size.width.round().max(0.0) as u32,
                        rect.size.height.round().max(0.0) as u32,
                    );
                    let cursor = (position.x.round() as i32, position.y.round() as i32);
                    let _ = tx.send_blocking(DesktopCommand::ToggleQuickPopup { anchor, cursor });
                } else if toggle_main {
                    let _ = tx.send_blocking(DesktopCommand::ToggleMainWindow);
                }
            }
        }
    });

    TrayHandle { _tray: tray }
}

#[cfg(target_os = "linux")]
struct LinuxTray {
    state: Arc<AppState>,
    tx: Sender<DesktopCommand>,
    icon_pixmap: Vec<ksni::Icon>,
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
            for px in rgba.chunks_exact(4) {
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

    let service = LinuxTray {
        state,
        tx,
        icon_pixmap,
    };
    let handle = service.spawn().ok();
    TrayHandle { _handle: handle }
}
