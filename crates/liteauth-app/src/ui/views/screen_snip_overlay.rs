use std::sync::Arc;

use gpui::{
    div, img, prelude::*, px, Bounds, Context, EventEmitter, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, RenderImage, Window,
};
use liteauth_core::format::format_error_message;
use liteauth_core::qr::ScreenRegion;
use liteauth_core::state::ParsedAccountPreview;

use crate::app_controller::AppController;
use crate::theme::ThemePalette;
use crate::ui::primitives::button::{md_button, ButtonVariant};

pub enum ScreenSnipEvent {
    Decoded(Vec<ParsedAccountPreview>),
    Cancelled,
}

/// Interactive screen-region QR snipping overlay.
/// Displays the captured virtual screen PNG, lets the user drag a selection rectangle,
/// maps display coordinates into physical image coordinates, and decodes any QR codes inside.
pub struct ScreenSnipOverlay {
    controller: Entity<AppController>,
    core_state: Arc<liteauth_core::state::AppState>,
    image_width: u32,
    image_height: u32,
    render_image: Option<Arc<RenderImage>>,
    stage_bounds: Option<Bounds<Pixels>>,
    drag_start: Option<Point<Pixels>>,
    drag_current: Option<Point<Pixels>>,
    busy: bool,
    error: Option<String>,
}

impl Drop for ScreenSnipOverlay {
    fn drop(&mut self) {
        self.render_image = None;
        let _ = self.core_state.cancel_screen_snip();
    }
}

use gpui::Entity;

impl EventEmitter<ScreenSnipEvent> for ScreenSnipOverlay {}

impl ScreenSnipOverlay {
    pub fn new(
        controller: Entity<AppController>,
        core_state: Arc<liteauth_core::state::AppState>,
        width: u32,
        height: u32,
        png_bytes: &[u8],
    ) -> Self {
        let render_image = decode_render_image(png_bytes);
        Self {
            controller,
            core_state,
            image_width: width,
            image_height: height,
            render_image,
            stage_bounds: None,
            drag_start: None,
            drag_current: None,
            busy: false,
            error: None,
        }
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.render_image = None;
        let _ = self.core_state.cancel_screen_snip();
        cx.emit(ScreenSnipEvent::Cancelled);
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.error = None;
        self.drag_start = Some(ev.position);
        self.drag_current = Some(ev.position);
        cx.notify();
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.drag_start.is_some() {
            self.drag_current = Some(ev.position);
            cx.notify();
        }
    }

    fn on_mouse_up(&mut self, ev: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(start) = self.drag_start.take() else {
            return;
        };
        let end = ev.position;
        self.drag_current = None;

        let Some(stage) = self.stage_bounds else {
            return;
        };
        let Some(region) =
            map_selection_to_image_region(start, end, stage, self.image_width, self.image_height)
        else {
            self.error = Some("选区过小，请框选完整的二维码区域".to_string());
            cx.notify();
            return;
        };

        self.busy = true;
        cx.notify();
        let core_state = self.controller.read(cx).core_state();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { core_state.finish_screen_snip(region) })
                .await;
            let _ = this.update(cx, |overlay, cx| {
                overlay.busy = false;
                match res {
                    Ok(previews) => {
                        overlay.render_image = None;
                        cx.emit(ScreenSnipEvent::Decoded(previews));
                    }
                    Err(err) => {
                        overlay.error = Some(format_error_message(&err));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for ScreenSnipOverlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.controller.read(cx).settings().theme;
        let palette = ThemePalette::resolve(theme, window.appearance());
        let entity = cx.entity();

        let selection_rect = match (self.drag_start, self.drag_current, self.stage_bounds) {
            (Some(a), Some(b), Some(stage)) => {
                let left =
                    (f32::from(a.x).min(f32::from(b.x)) - f32::from(stage.origin.x)).max(0.0);
                let top = (f32::from(a.y).min(f32::from(b.y)) - f32::from(stage.origin.y)).max(0.0);
                let width = (f32::from(a.x) - f32::from(b.x)).abs();
                let height = (f32::from(a.y) - f32::from(b.y)).abs();
                Some((left, top, width, height))
            }
            _ => None,
        };

        div()
            .id("screen-snip-overlay")
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .bg(gpui::rgb(0x000000))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(palette.surface_elevated)
                    .border_b_1()
                    .border_color(palette.divider)
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(palette.text_primary)
                            .child(if self.busy {
                                "正在识别二维码..."
                            } else {
                                "拖动鼠标框选屏幕中的 2FA 二维码区域（Esc 取消）"
                            }),
                    )
                    .child(md_button(
                        "snip-cancel-btn",
                        "取消",
                        ButtonVariant::Secondary,
                        self.busy,
                        palette,
                        cx.listener(|this, _, _, cx| this.cancel(cx)),
                    )),
            )
            .when_some(self.error.clone(), |this, err| {
                this.child(
                    div()
                        .px(px(12.0))
                        .py(px(6.0))
                        .bg(palette.warning_bg)
                        .text_size(px(12.0))
                        .text_color(palette.warning)
                        .child(err),
                )
            })
            .child(
                div()
                    .id("snip-stage")
                    .relative()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .cursor_crosshair()
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
                    .on_mouse_move(cx.listener(Self::on_mouse_move))
                    .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
                    .child(
                        gpui::canvas(
                            move |bounds, _window, cx| {
                                entity.update(cx, |overlay, _| {
                                    overlay.stage_bounds = Some(bounds);
                                });
                            },
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .when_some(self.render_image.clone(), |this, image| {
                        this.child(img(image).size_full().object_fit(gpui::ObjectFit::Contain))
                    })
                    .when_some(selection_rect, |this, (left, top, width, height)| {
                        this.child(
                            div()
                                .absolute()
                                .left(px(left))
                                .top(px(top))
                                .w(px(width))
                                .h(px(height))
                                .bg(palette.selection_fill)
                                .border_2()
                                .border_color(palette.primary),
                        )
                    }),
            )
    }
}

fn decode_render_image(png_bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let mut rgba = image::load_from_memory(png_bytes).ok()?.into_rgba8();
    // GPUI RenderImage expects BGRA pixel order on desktop backends
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let frame = image::Frame::new(rgba);
    Some(Arc::new(RenderImage::new(vec![frame])))
}

/// Maps a drag rectangle inside a letterboxed `ObjectFit::Contain` stage into pixel coordinates
/// of the underlying captured image.
pub fn map_selection_to_image_region(
    start: Point<Pixels>,
    end: Point<Pixels>,
    stage: Bounds<Pixels>,
    img_w: u32,
    img_h: u32,
) -> Option<ScreenRegion> {
    if img_w == 0 || img_h == 0 {
        return None;
    }
    let stage_w = f32::from(stage.size.width).max(1.0);
    let stage_h = f32::from(stage.size.height).max(1.0);
    let scale = (stage_w / img_w as f32).min(stage_h / img_h as f32);
    let drawn_w = img_w as f32 * scale;
    let drawn_h = img_h as f32 * scale;
    let offset_x = f32::from(stage.origin.x) + (stage_w - drawn_w) * 0.5;
    let offset_y = f32::from(stage.origin.y) + (stage_h - drawn_h) * 0.5;

    let left =
        ((f32::from(start.x).min(f32::from(end.x)) - offset_x) / scale).clamp(0.0, img_w as f32);
    let right =
        ((f32::from(start.x).max(f32::from(end.x)) - offset_x) / scale).clamp(0.0, img_w as f32);
    let top =
        ((f32::from(start.y).min(f32::from(end.y)) - offset_y) / scale).clamp(0.0, img_h as f32);
    let bottom =
        ((f32::from(start.y).max(f32::from(end.y)) - offset_y) / scale).clamp(0.0, img_h as f32);

    let width = (right - left).round() as u32;
    let height = (bottom - top).round() as u32;
    if width < 16 || height < 16 {
        return None;
    }
    Some(ScreenRegion {
        x: left.round() as u32,
        y: top.round() as u32,
        width,
        height,
    })
}
