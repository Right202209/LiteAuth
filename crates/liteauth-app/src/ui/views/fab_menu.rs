use gpui::{
    div, prelude::*, px, App, ClickEvent, ElementId, IntoElement, MouseButton, SharedString, Window,
};

use crate::theme::ThemePalette;
use crate::ui::primitives::icon::render_icon;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddMode {
    Manual,
    Uri,
    Qr,
    Batch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FabAction {
    Add(AddMode),
    ScreenSnip,
}

const FAB_ITEMS: &[(FabAction, &str, &str)] = &[
    (
        FabAction::Add(AddMode::Manual),
        "icons/key.svg",
        "手动输入密钥",
    ),
    (
        FabAction::Add(AddMode::Uri),
        "icons/link.svg",
        "粘贴 otpauth:// 链接",
    ),
    (
        FabAction::Add(AddMode::Qr),
        "icons/qr.svg",
        "图片 / 剪贴板添加",
    ),
    (FabAction::ScreenSnip, "icons/crop.svg", "截图扫码添加"),
    (
        FabAction::Add(AddMode::Batch),
        "icons/import.svg",
        "批量迁移 / 备份导入",
    ),
];

/// Material Design 3 floating action button (`+`) with 5-item speed dial menu.
pub fn fab_menu_overlay(
    open: bool,
    palette: ThemePalette,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_select: impl Fn(FabAction, &ClickEvent, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let mut stack = div()
        .absolute()
        .right(px(18.0))
        .bottom(px(20.0))
        .flex()
        .flex_col()
        .items_end()
        .gap(px(10.0));

    if open {
        let mut menu = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .p(px(6.0))
            .min_w(px(200.0))
            .rounded(px(14.0))
            .bg(palette.surface_elevated)
            .border_1()
            .border_color(palette.divider)
            .shadow_lg()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());

        for (idx, &(action, icon_path, label)) in FAB_ITEMS.iter().enumerate() {
            let cb = on_select.clone();
            menu = menu.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "fab-item-{idx}"
                    ))))
                    .debug_selector(move || format!("fab-item-{idx}"))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(12.0))
                    .py(px(9.0))
                    .rounded(px(10.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(palette.surface_hover))
                    .on_click(move |ev, window, cx| {
                        cx.stop_propagation();
                        cb(action, ev, window, cx);
                    })
                    .child(render_icon(icon_path, 17.0, palette.primary))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(palette.text_primary)
                            .child(label),
                    ),
            );
        }
        stack = stack.child(menu);
    }

    stack.child(
        div()
            .id("md3-fab-btn")
            .debug_selector(|| "md3-fab-btn".into())
            .flex()
            .items_center()
            .justify_center()
            .size(px(54.0))
            .rounded(px(16.0))
            .bg(palette.primary_container)
            .shadow_md()
            .occlude()
            .cursor_pointer()
            .hover(move |s| s.bg(palette.primary))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_click(move |ev, window, cx| {
                cx.stop_propagation();
                on_toggle(ev, window, cx);
            })
            .child(render_icon(
                if open {
                    "icons/close.svg"
                } else {
                    "icons/plus.svg"
                },
                24.0,
                palette.on_primary_container,
            )),
    )
}
