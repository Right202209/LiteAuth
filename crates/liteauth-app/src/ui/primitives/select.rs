use gpui::{
    div, px, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::theme::ThemePalette;

/// Material Design 3 segmented choice chip bar (clean, zero-z-index-clipping alternative to HTML `<select>`).
pub fn md_choice_bar<T: Copy + PartialEq + 'static>(
    group_id: &'static str,
    options: &[(T, &'static str)],
    selected: T,
    palette: ThemePalette,
    on_select: impl Fn(T, &ClickEvent, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let mut row = div().flex().flex_wrap().gap(px(6.0)).w_full();

    for (idx, &(value, label)) in options.iter().enumerate() {
        let is_selected = value == selected;
        let bg = if is_selected {
            palette.primary_container
        } else {
            palette.surface
        };
        let text_color = if is_selected {
            palette.on_primary_container
        } else {
            palette.text_secondary
        };
        let border = if is_selected {
            palette.primary
        } else {
            palette.border
        };
        let cb = on_select.clone();
        row = row.child(
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{group_id}-{idx}"
                ))))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(8.0))
                .bg(bg)
                .border_1()
                .border_color(border)
                .text_size(px(12.0))
                .font_weight(if is_selected {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(text_color)
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(if is_selected {
                        bg
                    } else {
                        palette.surface_hover
                    })
                })
                .on_click(move |ev, window, cx| cb(value, ev, window, cx))
                .child(label),
        );
    }
    row
}
