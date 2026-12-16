use gpui::{
    div, px, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::theme::ThemePalette;
use crate::ui::primitives::icon::render_icon;

/// Material Design 3 checkbox row with label and optional disabled state.
pub fn md_checkbox_row(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    disabled: bool,
    palette: ThemePalette,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let box_bg = if checked {
        palette.primary
    } else {
        gpui::transparent_black()
    };
    let box_border = if checked {
        palette.primary
    } else {
        palette.border
    };

    let checkbox = div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(18.0))
        .rounded(px(4.0))
        .bg(box_bg)
        .border_1()
        .border_color(box_border)
        .flex_shrink_0()
        .when(checked, |this| {
            this.child(render_icon("icons/check.svg", 13.0, palette.on_primary))
        });

    let mut row = div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .py(px(6.0))
        .px(px(4.0))
        .rounded(px(8.0))
        .child(
            div()
                .flex_1()
                .text_size(px(13.0))
                .text_color(palette.text_primary)
                .child(label.into()),
        )
        .child(checkbox);

    if disabled {
        row = row.opacity(0.45);
    } else {
        row = row
            .cursor_pointer()
            .hover(move |s| s.bg(palette.surface_hover))
            .on_click(on_toggle);
    }
    row
}

trait WhenExt: Sized {
    fn when(self, cond: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if cond {
            f(self)
        } else {
            self
        }
    }
}

impl WhenExt for gpui::Div {}
