use gpui::{
    div, px, AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::theme::ThemePalette;
use crate::ui::primitives::button::md_icon_button;

/// Material Design 3 modal dialog wrapper with dimmed backdrop, header, scrollable body, and close button.
pub fn md_modal(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    palette: ThemePalette,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    body: AnyElement,
) -> impl IntoElement {
    md_modal_with_banner(id, title, palette, on_close, None, body)
}

/// Keeps the optional banner below the title while the body scrolls.
pub fn md_modal_with_banner(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    palette: ThemePalette,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    banner: Option<AnyElement>,
    body: AnyElement,
) -> impl IntoElement {
    let on_close = std::rc::Rc::new(on_close);
    let backdrop_close = std::rc::Rc::clone(&on_close);
    div()
        .id(id)
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p(px(14.0))
        .bg(palette.backdrop)
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            // Stop backdrop mousedown from falling through to underlying list
            window.prevent_default();
            let _ = cx;
        })
        .on_click(move |ev, window, cx| {
            backdrop_close(ev, window, cx);
        })
        .child(
            div()
                .id("modal-card-surface")
                .flex()
                .flex_col()
                .w_full()
                .max_w(px(360.0))
                .max_h(px(580.0))
                .rounded(px(16.0))
                .bg(palette.surface_elevated)
                .border_1()
                .border_color(palette.divider)
                .shadow_lg()
                .overflow_hidden()
                .on_click(|_, _, cx| {
                    cx.stop_propagation();
                })
                .child(
                    div()
                        .debug_selector(|| "modal-header".into())
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_between()
                        .px(px(16.0))
                        .py(px(12.0))
                        .border_b_1()
                        .border_color(palette.divider)
                        .child(
                            div()
                                .text_size(px(16.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child(title.into()),
                        )
                        .child(md_icon_button(
                            "modal-close-btn",
                            "icons/close.svg",
                            18.0,
                            false,
                            palette,
                            move |ev, window, cx| on_close(ev, window, cx),
                        )),
                )
                .children(banner)
                .child(
                    div()
                        .id("modal-body-scroll")
                        .debug_selector(|| "modal-body-scroll".into())
                        .flex_1()
                        .overflow_y_scroll()
                        .p(px(16.0))
                        .child(body),
                ),
        )
}
