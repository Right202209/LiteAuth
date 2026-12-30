use gpui::{
    div, prelude::*, px, AnyElement, App, ClickEvent, Entity, IntoElement, MouseButton, Window,
};

use crate::app_controller::AppView;
use crate::theme::ThemePalette;
use crate::ui::primitives::button::md_icon_button;
use crate::ui::primitives::icon::render_icon;
use crate::ui::primitives::text_input::TextInput;

pub struct TopBarProps {
    pub active_view: AppView,
    pub overflow_menu_open: bool,
    pub search_open: bool,
    pub always_on_top: bool,
    pub search_input: Entity<TextInput>,
    pub palette: ThemePalette,
}

pub type TopBarClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
pub type ViewSelectHandler = Box<dyn Fn(AppView, &ClickEvent, &mut Window, &mut App)>;

pub struct TopBarCallbacks {
    pub on_toggle_view_menu: TopBarClickHandler,
    pub on_toggle_search: TopBarClickHandler,
    pub on_clear_search: TopBarClickHandler,
    pub on_toggle_always_on_top: TopBarClickHandler,
    pub on_toggle_overflow: TopBarClickHandler,
}

pub struct TopBarMenusProps {
    pub active_view: AppView,
    pub view_menu_open: bool,
    pub overflow_menu_open: bool,
    pub can_lock: bool,
    pub palette: ThemePalette,
}

pub type TopBarDismissHandler = Box<dyn Fn(&mut Window, &mut App)>;

pub struct TopBarMenusCallbacks {
    pub on_select_view: ViewSelectHandler,
    pub on_open_settings: TopBarClickHandler,
    pub on_lock: TopBarClickHandler,
    pub on_dismiss: TopBarDismissHandler,
}

/// Top navigation bar: title view switcher trigger, expandable search pill, Always-on-Top pin,
/// search button, and `⋮` overflow trigger.
///
/// Dropdown menus are rendered via [`render_top_bar_menus`] as a top-level overlay sibling in
/// `MainWindow` so they always paint above the account list and Base64 view content.
pub fn render_top_bar(props: TopBarProps, callbacks: TopBarCallbacks) -> impl IntoElement {
    let palette = props.palette;
    let on_toggle_view_menu = callbacks.on_toggle_view_menu;
    let on_toggle_search = callbacks.on_toggle_search;
    let on_clear_search = callbacks.on_clear_search;
    let on_toggle_always_on_top = callbacks.on_toggle_always_on_top;
    let on_toggle_overflow = callbacks.on_toggle_overflow;

    let title_label = match props.active_view {
        AppView::Authenticator => "LiteAuth",
        AppView::Base64 => "Base64 编解码",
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
}

/// Renders open top-bar dropdown menus (`view_menu` / `overflow_menu`) inside a full-viewport
/// transparent dismiss layer mounted after main body content in `MainWindow`.
///
/// The dismiss layer uses `.occlude()` so outside clicks and second clicks on the top-bar trigger
/// buttons cleanly close the open menu without double-toggling or clicking through to underlying
/// cards/buttons.
pub fn render_top_bar_menus(
    props: TopBarMenusProps,
    callbacks: TopBarMenusCallbacks,
) -> Option<AnyElement> {
    let palette = props.palette;
    let on_select_view = callbacks.on_select_view;
    let on_open_settings = callbacks.on_open_settings;
    let on_lock = callbacks.on_lock;
    let on_dismiss = callbacks.on_dismiss;

    let menu = if props.view_menu_open {
        let select_auth = std::rc::Rc::new(on_select_view);
        let select_b64 = std::rc::Rc::clone(&select_auth);
        div()
            .id("topbar-view-menu")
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
            .occlude()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Right, |_, _, cx| {
                cx.stop_propagation();
            })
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
                "Base64 编解码",
                props.active_view == AppView::Base64,
                palette,
                move |ev, window, cx| {
                    cx.stop_propagation();
                    select_b64(AppView::Base64, ev, window, cx);
                },
            ))
            .into_any_element()
    } else if props.overflow_menu_open {
        div()
            .id("topbar-overflow-menu")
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
            .occlude()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Right, |_, _, cx| {
                cx.stop_propagation();
            })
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
            })
            .into_any_element()
    } else {
        return None;
    };

    let dismiss_left = std::rc::Rc::new(on_dismiss);
    let dismiss_right = std::rc::Rc::clone(&dismiss_left);

    Some(
        div()
            .id("topbar-menu-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                dismiss_left(window, cx);
            })
            .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                cx.stop_propagation();
                dismiss_right(window, cx);
            })
            .child(menu)
            .into_any_element(),
    )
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
