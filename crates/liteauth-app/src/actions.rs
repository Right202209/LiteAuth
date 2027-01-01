use gpui::{actions, App, KeyBinding};

actions!(
    liteauth,
    [
        FocusSearch,
        NewAccount,
        LockVault,
        PasteClipboardQr,
        DismissOrHide,
        SelectNext,
        SelectPrev,
        SwitchQuickPopupBase64,
        ActivateSelected,
        InputBackspace,
        InputDelete,
        InputLeft,
        InputRight,
        InputSelectLeft,
        InputSelectRight,
        InputHome,
        InputEnd,
        InputSelectAll,
        InputCopy,
        InputCut,
        InputPaste,
        InputSubmit,
    ]
);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        // Window-level shortcuts
        KeyBinding::new("ctrl-f", FocusSearch, Some("MainWindow")),
        KeyBinding::new("ctrl-n", NewAccount, Some("MainWindow")),
        KeyBinding::new("ctrl-l", LockVault, Some("MainWindow")),
        KeyBinding::new("ctrl-v", PasteClipboardQr, Some("MainWindow")),
        KeyBinding::new("escape", DismissOrHide, Some("MainWindow")),
        KeyBinding::new("down", SelectNext, Some("MainWindow")),
        KeyBinding::new("up", SelectPrev, Some("MainWindow")),
        KeyBinding::new("enter", ActivateSelected, Some("MainWindow")),
        // QuickPopup shortcuts
        KeyBinding::new("ctrl-b", SwitchQuickPopupBase64, Some("QuickPopup")),
        KeyBinding::new("escape", DismissOrHide, Some("QuickPopup")),
        KeyBinding::new("down", SelectNext, Some("QuickPopup")),
        KeyBinding::new("up", SelectPrev, Some("QuickPopup")),
        KeyBinding::new("enter", ActivateSelected, Some("QuickPopup")),
        // TextInput shortcuts
        KeyBinding::new("backspace", InputBackspace, Some("TextInput")),
        KeyBinding::new("delete", InputDelete, Some("TextInput")),
        KeyBinding::new("left", InputLeft, Some("TextInput")),
        KeyBinding::new("right", InputRight, Some("TextInput")),
        KeyBinding::new("shift-left", InputSelectLeft, Some("TextInput")),
        KeyBinding::new("shift-right", InputSelectRight, Some("TextInput")),
        KeyBinding::new("home", InputHome, Some("TextInput")),
        KeyBinding::new("end", InputEnd, Some("TextInput")),
        KeyBinding::new("ctrl-a", InputSelectAll, Some("TextInput")),
        KeyBinding::new("ctrl-c", InputCopy, Some("TextInput")),
        KeyBinding::new("ctrl-x", InputCut, Some("TextInput")),
        KeyBinding::new("ctrl-v", InputPaste, Some("TextInput")),
        KeyBinding::new("enter", InputSubmit, Some("TextInput")),
    ]);
}
