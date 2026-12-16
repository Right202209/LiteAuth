use gpui::{rgba, Hsla, WindowAppearance};
use liteauth_core::vault::model::ThemeMode;

/// Material Design 3 palette tokens matching Google Authenticator & `docs/PRD.md`.
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub bg: Hsla,
    pub surface: Hsla,
    pub surface_hover: Hsla,
    pub surface_elevated: Hsla,
    pub divider: Hsla,
    pub border: Hsla,

    pub primary: Hsla,
    pub primary_hover: Hsla,
    pub primary_container: Hsla,
    pub on_primary: Hsla,
    pub on_primary_container: Hsla,

    pub warning: Hsla,
    pub on_warning: Hsla,
    pub warning_bg: Hsla,

    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_tertiary: Hsla,

    pub snackbar_bg: Hsla,
    pub snackbar_text: Hsla,
    pub backdrop: Hsla,
    pub timer_track: Hsla,
    pub qr_bg: Hsla,
    pub selection_fill: Hsla,
}

impl ThemePalette {
    pub fn light() -> Self {
        Self {
            is_dark: false,
            bg: rgba(0xffffffff).into(),
            surface: rgba(0xf8f9faff).into(),
            surface_hover: rgba(0xf1f3f4ff).into(),
            surface_elevated: rgba(0xffffffff).into(),
            divider: rgba(0xe8eaedff).into(),
            border: rgba(0xdadce0ff).into(),

            primary: rgba(0x1a73e8ff).into(),
            primary_hover: rgba(0x1765ccff).into(),
            primary_container: rgba(0xd3e3fdff).into(),
            on_primary: rgba(0xffffffff).into(),
            on_primary_container: rgba(0x041e49ff).into(),

            warning: rgba(0xd93025ff).into(),
            on_warning: rgba(0xffffffff).into(),
            warning_bg: rgba(0xfce8e6ff).into(),

            text_primary: rgba(0x202124ff).into(),
            text_secondary: rgba(0x5f6368ff).into(),
            text_tertiary: rgba(0x80868bff).into(),

            snackbar_bg: rgba(0x323232ff).into(),
            snackbar_text: rgba(0xffffffff).into(),
            backdrop: rgba(0x20212473).into(),
            timer_track: rgba(0xe8eaedff).into(),
            qr_bg: rgba(0xffffffff).into(),
            selection_fill: rgba(0x1a73e833).into(),
        }
    }

    pub fn dark() -> Self {
        Self {
            is_dark: true,
            bg: rgba(0x1f1f1fff).into(),
            surface: rgba(0x28292aff).into(),
            surface_hover: rgba(0x303134ff).into(),
            surface_elevated: rgba(0x2d2e30ff).into(),
            divider: rgba(0x3c4043ff).into(),
            border: rgba(0x5f6368ff).into(),

            primary: rgba(0x8ab4f8ff).into(),
            primary_hover: rgba(0xaecbfaff).into(),
            primary_container: rgba(0x004a77ff).into(),
            on_primary: rgba(0x062e6fff).into(),
            on_primary_container: rgba(0xc2e7ffff).into(),

            warning: rgba(0xf28b82ff).into(),
            on_warning: rgba(0x1f1f1fff).into(),
            warning_bg: rgba(0x3c2524ff).into(),

            text_primary: rgba(0xe8eaedff).into(),
            text_secondary: rgba(0x9aa0a6ff).into(),
            text_tertiary: rgba(0x757b80ff).into(),

            snackbar_bg: rgba(0xe8eaedff).into(),
            snackbar_text: rgba(0x1f1f1fff).into(),
            backdrop: rgba(0x000000a6).into(),
            timer_track: rgba(0x3c4043ff).into(),
            qr_bg: rgba(0xffffffff).into(),
            selection_fill: rgba(0x8ab4f838).into(),
        }
    }

    pub fn resolve(mode: ThemeMode, appearance: WindowAppearance) -> Self {
        match mode {
            ThemeMode::Light => Self::light(),
            ThemeMode::Dark => Self::dark(),
            ThemeMode::System => match appearance {
                WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
                WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
            },
        }
    }
}
