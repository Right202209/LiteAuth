use gpui::{div, prelude::*, px, App, ClickEvent, Entity, IntoElement, Window};

use crate::app_controller::AppView;
use crate::theme::ThemePalette;
use crate::ui::primitives::button::md_icon_button;
use crate::ui::primitives::icon::render_icon;
use crate::ui::primitives::text_input::TextInput;

pub struct TopBarProps {
    pub active_view: AppView,
    pub view_menu_open: bool,
    pub overflow_menu_open: bool,
    pub search_open: bool,
    pub always_on_top: bool,
    pub can_lock: bool,
    pub search_input: Entity<TextInput>,
    pub palette: ThemePalette,
}

pub struct TopBarCallbacks {
    pub on_toggle_view_menu: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub on_select_view: Box<dyn Fn(AppView, &ClickEvent, &mut Window, &mut App)>,
    pub on_toggle_search: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub on_clear_search: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub on_toggle_always_on_top: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub on_toggle_overflow: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub on_open_settings: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub on_lock: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
}

/// Top navigation bar: title view switcher dropdown, expandable search pill, Always-on-Top pin,
/// search button, and `⋮` overflow menu.
pub fn render_top_bar(props: TopBarProps, callbacks: TopBarCallbacks) -> impl IntoElement {
    let palette = props.palette;
    let on_toggle_view_menu = callbacks.on_toggle_view_menu;
    let on_select_view = callbacks.on_select_view;
    let on_toggle_search = callbacks.on_toggle_search;
    let on_clear_search = callbacks.on_clear_search;
    let on_toggle_always_on_top = callbacks.on_toggle_always_on_top;
    let on_toggle_overflow = callbacks.on_toggle_overflow;
    let on_open_settings = callbacks.on_open_settings;
    let on_lock = callbacks.on_lock;

    let title_label = match props.active_view {
        AppView::Authenticator => "LiteAuth",
        AppView::Base64 => "Base64 解码",
    };

    div()
        .relative()
        .flex()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(52.0))
        .px(px(12.0))
        .gap(px(8.0))
        .bg(palette.bg)
        .border_b_1()
        .border_color(palette.divider)
        .child(
            if props.search_open && props.active_view == AppView::Authenticator {
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .gap(px(6.0))
                    .child(div().flex_1().child(props.search_input.clone()))
                    .child(md_icon_button(
                        "topbar-search-close",
                        "icons/close.svg",
                        16.0,
                        false,
                        palette,
                        move |ev, window, cx| on_clear_search(ev, window, cx),
                    ))
                    .into_any_element()
            } else {
                div()
                    .id("topbar-view-switcher-btn")
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(10.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(palette.surface_hover))
                    .on_click(move |ev, window, cx| {
                        cx.stop_propagation();
                        on_toggle_view_menu(ev, window, cx);
                    })
                    .child(render_icon(
                        match props.active_view {
                            AppView::Authenticator => "icons/shield-key.svg",
                            AppView::Base64 => "icons/code.svg",
                        },
                        20.0,
                        palette.primary,
                    ))
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(title_label),
                    )
                    .child(render_icon(
                        "icons/chevron-down.svg",
                        15.0,
                        palette.text_secondary,
                    ))
                    .into_any_element()
            },
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(md_icon_button(
                    "topbar-pin-btn",
                    "icons/pin.svg",
                    16.0,
                    props.always_on_top,
                    palette,
                    move |ev, window, cx| on_toggle_always_on_top(ev, window, cx),
                ))
                .when(
                    props.active_view == AppView::Authenticator && !props.search_open,
                    |this| {
                        this.child(md_icon_button(
                            "topbar-search-btn",
                            "icons/search.svg",
                            18.0,
                            false,
                            palette,
                            move |ev, window, cx| on_toggle_search(ev, window, cx),
                        ))
                    },
                )
                .child(md_icon_button(
                    "topbar-overflow-btn",
                    "icons/more-vert.svg",
                    18.0,
                    props.overflow_menu_open,
                    palette,
                    move |ev, window, cx| {
                        cx.stop_propagation();
                        on_toggle_overflow(ev, window, cx);
                    },
                )),
        )
        // View switcher dropdown menu
        .when(props.view_menu_open, |this| {
            let select_auth = std::rc::Rc::new(on_select_view);
            let select_b64 = std::rc::Rc::clone(&select_auth);
            this.child(
                div()
                    .absolute()
                    .left(px(12.0))
                    .top(px(48.0))
                    .w(px(210.0))
                    .p(px(6.0))
                    .rounded(px(12.0))
                    .bg(palette.surface_elevated)
                    .border_1()
                    .border_color(palette.divider)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(view_menu_item(
                        "view-switch-auth",
                        "icons/shield-key.svg",
                        "LiteAuth（2FA 验证）",
                        props.active_view == AppView::Authenticator,
                        palette,
                        move |ev, window, cx| {
                            cx.stop_propagation();
                            select_auth(AppView::Authenticator, ev, window, cx);
                        },
                    ))
                    .child(view_menu_item(
                        "view-switch-b64",
                        "icons/code.svg",
                        "Base64 解码",
                        props.active_view == AppView::Base64,
                        palette,
                        move |ev, window, cx| {
                            cx.stop_propagation();
                            select_b64(AppView::Base64, ev, window, cx);
                        },
                    )),
            )
        })
        // Right overflow menu
        .when(props.overflow_menu_open, |this| {
            this.child(
                div()
                    .absolute()
                    .right(px(12.0))
                    .top(px(48.0))
                    .w(px(184.0))
                    .p(px(6.0))
                    .rounded(px(12.0))
                    .bg(palette.surface_elevated)
                    .border_1()
                    .border_color(palette.divider)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .id("overflow-settings-item")
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(8.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(palette.surface_hover))
                            .on_click(move |ev, window, cx| {
                                cx.stop_propagation();
                                on_open_settings(ev, window, cx);
                            })
                            .child(render_icon(
                                "icons/settings.svg",
                                16.0,
                                palette.text_secondary,
                            ))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(palette.text_primary)
                                    .child("设置与备份"),
                            ),
                    )
                    .when(props.can_lock, |menu| {
                        menu.child(
                            div()
                                .id("overflow-lock-item")
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .px(px(10.0))
                                .py(px(8.0))
                                .rounded(px(8.0))
                                .cursor_pointer()
                                .hover(move |s| s.bg(palette.surface_hover))
                                .on_click(move |ev, window, cx| {
                                    cx.stop_propagation();
                                    on_lock(ev, window, cx);
                                })
                                .child(render_icon("icons/lock.svg", 16.0, palette.text_secondary))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(palette.text_primary)
                                        .child("立即锁定 (Ctrl+L)"),
                                ),
                        )
                    }),
            )
        })
}

fn view_menu_item(
    id: &'static str,
    icon_path: &'static str,
    label: &'static str,
    active: bool,
    palette: ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .px(px(10.0))
        .py(px(8.0))
        .rounded(px(8.0))
        .bg(if active {
            palette.primary_container
        } else {
            gpui::transparent_black()
        })
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if active {
                palette.primary_container
            } else {
                palette.surface_hover
            })
        })
        .on_click(on_click)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(render_icon(
                    icon_path,
                    16.0,
                    if active {
                        palette.on_primary_container
                    } else {
                        palette.text_secondary
                    },
                ))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(if active {
                            gpui::FontWeight::MEDIUM
                        } else {
                            gpui::FontWeight::NORMAL
                        })
                        .text_color(if active {
                            palette.on_primary_container
                        } else {
                            palette.text_primary
                        })
                        .child(label),
                ),
        )
        .when(active, |this| {
            this.child(render_icon(
                "icons/check.svg",
                14.0,
                palette.on_primary_container,
            ))
        })
}
