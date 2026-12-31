use gpui::{
    div, prelude::*, px, App, ClickEvent, Context, ElementId, IntoElement, MouseButton,
    MouseDownEvent, SharedString, Window,
};
use liteauth_core::format::{format_account_title, format_otp_code};
use liteauth_core::otp::OtpType;
use liteauth_core::vault::model::AccountOtpView;

use crate::theme::ThemePalette;
use crate::ui::primitives::button::{md_icon_button, MD_ICON_BUTTON_SIZE};
use crate::ui::primitives::countdown_timer::countdown_timer;
use crate::ui::primitives::icon::render_icon;

/// Drag payload attached to an `AccountCard` for reordering within the same `pinned` partition.
#[derive(Clone, Debug)]
pub struct DragAccount {
    pub id: String,
    pub title: String,
    pub pinned: bool,
    pub palette: ThemePalette,
}

pub struct DragAccountPreview {
    title: String,
    palette: ThemePalette,
}

impl DragAccountPreview {
    pub fn new(drag: &DragAccount) -> Self {
        Self {
            title: drag.title.clone(),
            palette: drag.palette,
        }
    }
}

impl Render for DragAccountPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(10.0))
            .bg(self.palette.surface_elevated)
            .border_1()
            .border_color(self.palette.primary)
            .shadow_md()
            .text_size(px(13.0))
            .text_color(self.palette.text_primary)
            .child(self.title.clone())
    }
}

pub type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
pub type MouseDownHandler = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;
pub type HoverHandler = Box<dyn Fn(bool, &mut Window, &mut App)>;
pub type DropHandler = Box<dyn Fn(&DragAccount, &mut Window, &mut App)>;

pub struct AccountCardCallbacks {
    pub on_copy: ClickHandler,
    pub on_refresh_hotp: ClickHandler,
    pub on_open_menu: ClickHandler,
    pub on_context_menu: MouseDownHandler,
    pub on_hover_change: HoverHandler,
    pub on_drop_reorder: DropHandler,
}

// Equal-height rows put the overflow, countdown and refresh controls on one axis.
fn card_line() -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .w_full()
        .h(px(MD_ICON_BUTTON_SIZE))
        .flex_shrink_0()
}

fn action_slot(index: usize, kind: &'static str) -> gpui::Div {
    div()
        .debug_selector(move || format!("card-{kind}-slot-{index}"))
        .flex()
        .items_center()
        .justify_center()
        .size(px(MD_ICON_BUTTON_SIZE))
        .flex_shrink_0()
}

/// Google Authenticator parity single-column 2FA card with fixed uniform height for O(1) virtualization.
#[allow(clippy::too_many_arguments)]
pub fn render_account_card(
    account: &AccountOtpView,
    index: usize,
    selected: bool,
    privacy_mask: bool,
    hovered_unmasked: bool,
    draggable: bool,
    palette: ThemePalette,
    callbacks: AccountCardCallbacks,
) -> impl IntoElement {
    let title = format_account_title(&account.issuer, &account.name);
    let masked = privacy_mask && !hovered_unmasked;
    let formatted_code = format_otp_code(&account.code, masked);
    let code_color = if account.otp_type == OtpType::Totp && account.is_expiring {
        palette.warning
    } else {
        palette.primary
    };

    let bg = if selected {
        palette.surface_hover
    } else {
        palette.surface
    };
    let border_color = if selected {
        palette.primary
    } else {
        palette.divider
    };

    let drag_payload = DragAccount {
        id: account.id.clone(),
        title: title.clone(),
        pinned: account.pinned,
        palette,
    };

    let on_copy = callbacks.on_copy;
    let on_refresh_hotp = callbacks.on_refresh_hotp;
    let on_open_menu = callbacks.on_open_menu;
    let on_context_menu = callbacks.on_context_menu;
    let on_hover_change = callbacks.on_hover_change;
    let on_drop_reorder = callbacks.on_drop_reorder;

    let mut card = div()
        .debug_selector(move || format!("account-card-{index}"))
        .id(ElementId::Name(SharedString::from(format!(
            "account-card-{index}"
        ))))
        .flex()
        .flex_col()
        .w_full()
        .h(px(94.0))
        .px(px(14.0))
        .py(px(4.0))
        .rounded(px(12.0))
        .bg(bg)
        .border_1()
        .border_color(border_color)
        .cursor_pointer()
        .hover(move |s| s.bg(palette.surface_hover))
        .on_hover(move |&hovered, window, cx| {
            on_hover_change(hovered, window, cx);
        })
        .on_click(move |ev, window, cx| {
            on_copy(ev, window, cx);
        })
        .on_mouse_down(MouseButton::Right, move |ev, window, cx| {
            on_context_menu(ev, window, cx);
        })
        .child(
            card_line()
                .child(
                    div()
                        .debug_selector(move || format!("card-title-{index}"))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(14.0))
                        .line_height(px(20.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(palette.text_primary)
                        .child(title),
                )
                .when(account.pinned, |this| {
                    this.child(render_icon("icons/pin.svg", 13.0, palette.primary))
                })
                .child(action_slot(index, "menu").child(md_icon_button(
                    ElementId::Name(SharedString::from(format!("card-menu-{index}"))),
                    "icons/more-vert.svg",
                    16.0,
                    false,
                    palette,
                    move |ev, window, cx| {
                        cx.stop_propagation();
                        on_open_menu(ev, window, cx);
                    },
                ))),
        )
        .child(
            card_line()
                .child(
                    div()
                        .debug_selector(move || format!("card-code-{index}"))
                        .flex_1()
                        .min_w_0()
                        .whitespace_nowrap()
                        .font_family("monospace")
                        .text_size(px(28.0))
                        .line_height(px(32.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(code_color)
                        .child(formatted_code),
                )
                .child(match account.otp_type {
                    OtpType::Totp => action_slot(index, "totp")
                        .child(countdown_timer(
                            account.remaining_ms,
                            account.period_ms,
                            account.is_expiring,
                            24.0,
                            palette,
                        ))
                        .into_any_element(),
                    OtpType::Hotp => action_slot(index, "hotp")
                        .child(md_icon_button(
                            ElementId::Name(SharedString::from(format!("card-hotp-{index}"))),
                            "icons/refresh.svg",
                            18.0,
                            false,
                            palette,
                            move |ev, window, cx| {
                                cx.stop_propagation();
                                on_refresh_hotp(ev, window, cx);
                            },
                        ))
                        .into_any_element(),
                }),
        )
        // The two fixed rows leave 16 px for a note, without moving the code.
        .when(!account.note.trim().is_empty(), |this| {
            this.child(
                div()
                    .debug_selector(move || format!("card-note-{index}"))
                    .w_full()
                    .truncate()
                    .line_height(px(16.0))
                    .text_size(px(11.0))
                    .text_color(palette.text_tertiary)
                    .child(account.note.clone()),
            )
        });

    if draggable {
        card = card
            .on_drag(drag_payload, |info: &DragAccount, _pos, _window, cx| {
                cx.new(|_| DragAccountPreview::new(info))
            })
            .on_drop(move |dragged: &DragAccount, window, cx| {
                on_drop_reorder(dragged, window, cx);
            });
    }

    div().w_full().px(px(12.0)).py(px(4.0)).child(card)
}
