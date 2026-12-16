use async_channel::Sender;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::desktop::tray::DesktopCommand;

/// Manages registration and dynamic rebinding of the global show/hide hotkey (default `Ctrl+Shift+A`).
pub struct GlobalHotkeyController {
    manager: Option<GlobalHotKeyManager>,
    active_hotkey: Option<HotKey>,
}

impl GlobalHotkeyController {
    pub fn new(initial_spec: &str, tx: Sender<DesktopCommand>) -> Self {
        let manager = GlobalHotKeyManager::new().ok();
        let mut controller = Self {
            manager,
            active_hotkey: None,
        };
        controller.update_hotkey(initial_spec);

        let receiver = GlobalHotKeyEvent::receiver().clone();
        std::thread::spawn(move || {
            while let Ok(event) = receiver.recv() {
                if event.state == HotKeyState::Pressed {
                    let _ = tx.send_blocking(DesktopCommand::ToggleMainWindow);
                }
            }
        });

        controller
    }

    pub fn update_hotkey(&mut self, spec: &str) {
        let Some(manager) = self.manager.as_ref() else {
            return;
        };
        if let Some(prev) = self.active_hotkey.take() {
            let _ = manager.unregister(prev);
        }
        if let Some(next) = parse_hotkey_spec(spec) {
            if manager.register(next).is_ok() {
                self.active_hotkey = Some(next);
            }
        }
    }
}

/// Parses human-readable shortcut strings like `"Ctrl+Shift+A"` or `"Alt+F2"`.
pub fn parse_hotkey_spec(spec: &str) -> Option<HotKey> {
    let mut modifiers = Modifiers::empty();
    let mut key_code: Option<Code> = None;

    for raw_part in spec.split('+') {
        let part = raw_part.trim().to_ascii_lowercase();
        if part.is_empty() {
            continue;
        }
        match part.as_str() {
            "ctrl" | "control" => modifiers |= Modifiers::CONTROL,
            "shift" => modifiers |= Modifiers::SHIFT,
            "alt" => modifiers |= Modifiers::ALT,
            "super" | "meta" | "win" | "cmd" => modifiers |= Modifiers::META,
            other => {
                key_code = parse_key_code(other);
            }
        }
    }

    let code = key_code?;
    let mods = if modifiers.is_empty() {
        None
    } else {
        Some(modifiers)
    };
    Some(HotKey::new(mods, code))
}

fn parse_key_code(token: &str) -> Option<Code> {
    match token {
        "a" => Some(Code::KeyA),
        "b" => Some(Code::KeyB),
        "c" => Some(Code::KeyC),
        "d" => Some(Code::KeyD),
        "e" => Some(Code::KeyE),
        "f" => Some(Code::KeyF),
        "g" => Some(Code::KeyG),
        "h" => Some(Code::KeyH),
        "i" => Some(Code::KeyI),
        "j" => Some(Code::KeyJ),
        "k" => Some(Code::KeyK),
        "l" => Some(Code::KeyL),
        "m" => Some(Code::KeyM),
        "n" => Some(Code::KeyN),
        "o" => Some(Code::KeyO),
        "p" => Some(Code::KeyP),
        "q" => Some(Code::KeyQ),
        "r" => Some(Code::KeyR),
        "s" => Some(Code::KeyS),
        "t" => Some(Code::KeyT),
        "u" => Some(Code::KeyU),
        "v" => Some(Code::KeyV),
        "w" => Some(Code::KeyW),
        "x" => Some(Code::KeyX),
        "y" => Some(Code::KeyY),
        "z" => Some(Code::KeyZ),
        "0" => Some(Code::Digit0),
        "1" => Some(Code::Digit1),
        "2" => Some(Code::Digit2),
        "3" => Some(Code::Digit3),
        "4" => Some(Code::Digit4),
        "5" => Some(Code::Digit5),
        "6" => Some(Code::Digit6),
        "7" => Some(Code::Digit7),
        "8" => Some(Code::Digit8),
        "9" => Some(Code::Digit9),
        "f1" => Some(Code::F1),
        "f2" => Some(Code::F2),
        "f3" => Some(Code::F3),
        "f4" => Some(Code::F4),
        "f5" => Some(Code::F5),
        "f6" => Some(Code::F6),
        "f7" => Some(Code::F7),
        "f8" => Some(Code::F8),
        "f9" => Some(Code::F9),
        "f10" => Some(Code::F10),
        "f11" => Some(Code::F11),
        "f12" => Some(Code::F12),
        "space" => Some(Code::Space),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_global_hotkey_strings() {
        assert!(parse_hotkey_spec("Ctrl+Shift+A").is_some());
        assert!(parse_hotkey_spec("Alt+F2").is_some());
        assert!(parse_hotkey_spec("").is_none());
        assert!(parse_hotkey_spec("Ctrl+Shift").is_none());
    }
}
