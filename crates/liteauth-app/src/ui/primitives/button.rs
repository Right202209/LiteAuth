use gpui::{
    div, px, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::theme::ThemePalette;
use crate::ui::primitives::icon::render_icon;

pub(crate) const MD_ICON_BUTTON_SIZE: f32 = 34.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Danger,
    Text,
}

/// Material Design 3 button primitive.
pub fn md_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    variant: ButtonVariant,
    disabled: bool,
    palette: ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (bg, hover_bg, text_color, border_color) = match variant {
        ButtonVariant::Primary => (
            palette.primary,
            palette.primary_hover,
            palette.on_primary,
            palette.primary,
        ),
        ButtonVariant::Secondary => (
            palette.surface,
            palette.surface_hover,
            palette.text_primary,
            palette.border,
        ),
        ButtonVariant::Danger => (
            palette.warning,
            palette.warning,
            palette.on_warning,
            palette.warning,
        ),
        ButtonVariant::Text => (
            gpui::transparent_black(),
            palette.surface_hover,
            palette.primary,
            gpui::transparent_black(),
        ),
    };

    let id = id.into();
    let mut el = div()
        .debug_selector(|| id.to_string())
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .px(px(14.0))
        .h(px(34.0))
        .rounded(px(18.0))
        .bg(bg)
        .border_1()
        .border_color(border_color)
        .text_size(px(13.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(text_color)
        .child(label.into());

    if disabled {
        el = el.opacity(0.45);
    } else {
        el = el
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(on_click);
    }
    el
}

/// Compact circular icon button (used in TopBar, AccountCard, Modals).
pub fn md_icon_button(
    id: impl Into<ElementId>,
    icon_path: &'static str,
    icon_size: f32,
    active: bool,
    palette: ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let icon_color = if active {
        palette.primary
    } else {
        palette.text_secondary
    };
    let bg = if active {
        palette.primary_container
    } else {
        gpui::transparent_black()
    };

    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(MD_ICON_BUTTON_SIZE))
        .rounded(px(MD_ICON_BUTTON_SIZE / 2.0))
        .bg(bg)
        .cursor_pointer()
        .hover(move |s| s.bg(palette.surface_hover))
        .on_click(on_click)
        .child(render_icon(icon_path, icon_size, icon_color))
}
