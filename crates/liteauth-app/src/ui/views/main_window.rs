use std::ops::Range;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, uniform_list, App, Context, Entity, FocusHandle, Focusable, MouseButton,
    Pixels, Point, ScrollStrategy, Subscription, Task, UniformListScrollHandle, Window,
};
use liteauth_core::format::format_error_message;
use liteauth_core::state::ParsedAccountPreview;
use liteauth_core::vault::model::{AccountOtpView, AuthMode, UpdateAccountInput};

use crate::actions::{
    ActivateSelected, DismissOrHide, FocusSearch, LockVault, NewAccount, PasteClipboardQr,
    SelectNext, SelectPrev,
};
use crate::app_controller::{AppController, AppEvent, AppView, MainWindowAction};
use crate::desktop::clipboard_import::recognize_clipboard;
#[cfg(target_os = "linux")]
use crate::desktop::screen_snip::capture_linux_region;
use crate::desktop::window_ops::{hide_main_for_snip, restore_main_after_snip};
use crate::theme::ThemePalette;
use crate::ui::primitives::button::{md_button, ButtonVariant};
use crate::ui::primitives::text_input::{TextInput, TextInputEvent, TextInputOptions};
use crate::ui::primitives::toast::md_snackbar;
use crate::ui::views::account_card::{render_account_card, AccountCardCallbacks, DragAccount};
use crate::ui::views::add_account_modal::{AddAccountModal, AddModalClosed};
use crate::ui::views::base64_view::Base64DecoderView;
use crate::ui::views::confirm_delete_dialog::render_confirm_delete_dialog;
use crate::ui::views::edit_account_modal::{EditAccountModal, EditModalClosed};
use crate::ui::views::empty_state::empty_state_view;
use crate::ui::views::fab_menu::{fab_menu_overlay, AddMode, FabAction};
use crate::ui::views::lock_screen::LockScreen;
use crate::ui::views::settings_modal::{SettingsModal, SettingsModalClosed};
use crate::ui::views::top_bar::{
    render_top_bar, render_top_bar_menus, TopBarCallbacks, TopBarMenusCallbacks, TopBarMenusProps,
    TopBarProps,
};
use crate::ui::views::vault_recovery_view::VaultRecoveryView;

#[derive(Clone)]
struct ContextMenuState {
    account: AccountOtpView,
    position: Point<Pixels>,
}

enum ModalInstance {
    Add {
        entity: Entity<AddAccountModal>,
        _sub: Subscription,
    },
    Edit {
        entity: Entity<EditAccountModal>,
        _sub: Subscription,
    },
    Delete(AccountOtpView),
    Settings {
        entity: Entity<SettingsModal>,
        _sub: Subscription,
    },
}

/// Primary 380×640 portrait LiteAuth window.
/// Hosts Google Authenticator 2FA list (`uniform_list`), TopBar view switcher, offline Base64 view,
/// FAB speed dial, LockScreen, VaultRecoveryView, Add/Edit/Delete/Settings modals,
/// and SnackBar toasts.
pub struct MainWindow {
    controller: Entity<AppController>,
    focus_handle: FocusHandle,
    active_view: AppView,
    view_menu_open: bool,
    overflow_menu_open: bool,
    fab_open: bool,
    search_open: bool,
    search_input: Entity<TextInput>,
    selected_id: Option<String>,
    hovered_card_id: Option<String>,
    context_menu: Option<ContextMenuState>,
    modal: Option<ModalInstance>,
    snip_active: bool,
    clipboard_import_pending: bool,
    async_generation: u64,
    scroll_handle: UniformListScrollHandle,
    lock_screen: Entity<LockScreen>,
    recovery_view: Entity<VaultRecoveryView>,
    base64_view: Entity<Base64DecoderView>,
    toast_message: Option<String>,
    toast_task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl Focusable for MainWindow {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl MainWindow {
    pub fn new(
        controller: Entity<AppController>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let theme_mode = controller.read(cx).settings().theme;
        let palette = ThemePalette::resolve(theme_mode, window.appearance());
        let focus_handle = cx.focus_handle();

        let search_input = cx.new(|cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "搜索发行方、账号名或备注...".into(),
                    ..Default::default()
                },
                palette,
                cx,
            )
        });
        let lock_screen = cx.new(|cx| LockScreen::new(controller.clone(), palette, window, cx));
        let recovery_view =
            cx.new(|cx| VaultRecoveryView::new(controller.clone(), palette, window, cx));
        let base64_view =
            cx.new(|cx| Base64DecoderView::new(controller.clone(), palette, window, cx));

        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(
            &controller,
            window,
            |this, _, event: &AppEvent, window, cx| match event {
                AppEvent::VaultUpdated | AppEvent::SettingsChanged(_) => {
                    cx.notify();
                }
                AppEvent::VaultLocked => {
                    this.reset_ui_on_lock(window, cx);
                }
                AppEvent::VaultUnlocked => {
                    this.lock_screen.update(cx, |ls, cx| ls.clear_sensitive(cx));
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                }
                AppEvent::ShowToast(msg) => {
                    this.show_toast(msg.clone(), cx);
                }
                AppEvent::RequestMainAction(action) => {
                    this.handle_main_action(*action, window, cx);
                }
                AppEvent::AlwaysOnTopChanged(_)
                | AppEvent::RequestShowMainWindow
                | AppEvent::RequestHideQuickPopup
                | AppEvent::RequestQuitApp => {}
            },
        ));
        subs.push(cx.observe(&controller, |_, _, cx| cx.notify()));
        subs.push(cx.subscribe_in(
            &search_input,
            window,
            |this, _, ev: &TextInputEvent, window, cx| match ev {
                TextInputEvent::Change => {
                    this.selected_id = None;
                    cx.notify();
                }
                TextInputEvent::Submit => {
                    this.on_activate_selected(&ActivateSelected, window, cx);
                }
                TextInputEvent::MaxLengthExceeded { .. } => {}
            },
        ));

        let mut win = Self {
            controller: controller.clone(),
            focus_handle,
            active_view: AppView::Authenticator,
            view_menu_open: false,
            overflow_menu_open: false,
            fab_open: false,
            search_open: false,
            search_input,
            selected_id: None,
            hovered_card_id: None,
            context_menu: None,
            modal: None,
            snip_active: false,
            clipboard_import_pending: false,
            async_generation: 0,
            scroll_handle: UniformListScrollHandle::new(),
            lock_screen,
            recovery_view,
            base64_view,
            toast_message: None,
            toast_task: None,
            _subs: subs,
        };

        // Consume any pending QuickPopup footer action queued while MainWindow was opening
        if let Some(pending) = controller.update(cx, |c, _| c.take_pending_main_action()) {
            win.handle_main_action(pending, window, cx);
        }

        win
    }

    pub fn active_view(&self) -> AppView {
        self.active_view
    }

    pub fn has_modal(&self) -> bool {
        self.modal.is_some()
    }

    pub fn toast_message(&self) -> Option<&str> {
        self.toast_message.as_deref()
    }

    pub fn base64_view(&self) -> Entity<Base64DecoderView> {
        self.base64_view.clone()
    }

    pub fn show_toast(&mut self, message: String, cx: &mut Context<Self>) {
        self.toast_message = Some(message);
        self.toast_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2_600))
                .await;
            let _ = this.update(cx, |win, cx| {
                win.toast_message = None;
                win.toast_task = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn filtered_accounts(&self, cx: &App) -> Vec<AccountOtpView> {
        let accounts = self.controller.read(cx).accounts();
        let query = self.search_input.read(cx).text().trim().to_lowercase();
        if query.is_empty() {
            return accounts.to_vec();
        }
        accounts
            .iter()
            .filter(|acc| {
                let haystack = format!("{} {} {}", acc.issuer, acc.name, acc.note).to_lowercase();
                haystack.contains(&query)
            })
            .cloned()
            .collect()
    }

    fn current_palette(&self, window: &Window, cx: &App) -> ThemePalette {
        ThemePalette::resolve(
            self.controller.read(cx).settings().theme,
            window.appearance(),
        )
    }

    fn close_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(modal) = self.modal.take() {
            match modal {
                ModalInstance::Add { entity, .. } => {
                    entity.update(cx, |m, cx| m.clear_sensitive(cx))
                }
                ModalInstance::Edit { entity, .. } => entity.update(cx, |m, cx| m.hide_secret(cx)),
                ModalInstance::Settings { entity, .. } => {
                    entity.update(cx, |m, cx| m.clear_sensitive(cx))
                }
                ModalInstance::Delete(_) => {}
            }
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn open_add_modal(
        &mut self,
        mode: AddMode,
        previews: Vec<ParsedAccountPreview>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);
        let palette = self.current_palette(window, cx);
        let modal =
            cx.new(|cx| AddAccountModal::new(self.controller.clone(), mode, previews, palette, cx));
        let sub = cx.subscribe_in(&modal, window, |this, _, _: &AddModalClosed, window, cx| {
            this.close_modal(window, cx);
        });
        self.modal = Some(ModalInstance::Add {
            entity: modal,
            _sub: sub,
        });
        cx.notify();
    }

    fn open_edit_modal(
        &mut self,
        account: AccountOtpView,
        reveal_open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let palette = self.current_palette(window, cx);
        let modal = cx.new(|cx| {
            EditAccountModal::new(self.controller.clone(), account, reveal_open, palette, cx)
        });
        let sub = cx.subscribe_in(
            &modal,
            window,
            |this, _, _: &EditModalClosed, window, cx| {
                this.close_modal(window, cx);
            },
        );
        self.modal = Some(ModalInstance::Edit {
            entity: modal,
            _sub: sub,
        });
        cx.notify();
    }

    fn open_settings_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let palette = self.current_palette(window, cx);
        let modal = cx.new(|cx| SettingsModal::new(self.controller.clone(), palette, cx));
        let sub = cx.subscribe_in(
            &modal,
            window,
            |this, _, _: &SettingsModalClosed, window, cx| {
                this.close_modal(window, cx);
            },
        );
        self.modal = Some(ModalInstance::Settings {
            entity: modal,
            _sub: sub,
        });
        cx.notify();
    }

    fn start_screen_snip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.snip_active || self.clipboard_import_pending {
            return;
        }
        #[cfg(target_os = "linux")]
        {
            self.start_linux_snip(window, cx);
        }
        #[cfg(windows)]
        {
            self.start_windows_snip(window, cx);
        }
    }

    #[cfg(target_os = "linux")]
    fn start_linux_snip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.hide_for_snip(window, cx) {
            return;
        }
        let wayland = cx.compositor_name() == "Wayland";
        let generation = self.async_generation;
        let core_state = self.controller.read(cx).core_state();
        let main = window.window_handle();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            let result = cx
                .background_executor()
                .spawn(async move {
                    match capture_linux_region(wayland).map_err(str::to_owned)? {
                        Some(png) => core_state
                            .decode_qr_image_bytes(&png)
                            .map(Some)
                            .map_err(|err| format_error_message(&err)),
                        None => Ok(None),
                    }
                })
                .await;
            let _ = cx.update_window(main, |_, window, cx| {
                let _ = this.update(cx, |win, cx| {
                    win.finish_snip(generation, result, window, cx)
                });
            });
        })
        .detach();
    }

    #[cfg(windows)]
    fn start_windows_snip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.hide_for_snip(window, cx) {
            return;
        }
        let generation = self.async_generation;
        let sequence_before = crate::desktop::window_ops::clipboard_sequence_number();
        let core_state = self.controller.read(cx).core_state();
        let main = window.window_handle();
        cx.spawn(async move |this, cx| {
            let launched = std::process::Command::new("explorer.exe")
                .arg("ms-screenclip:")
                .spawn()
                .is_ok();
            let result = if !launched {
                Err("无法启动系统截图，请按 Win+Shift+S 后重试".to_string())
            } else {
                let mut result = None;
                for _ in 0..80 {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    if crate::desktop::window_ops::clipboard_sequence_number() == sequence_before {
                        continue;
                    }
                    let state = core_state.clone();
                    if let Ok(items) = cx
                        .background_executor()
                        .spawn(async move { state.recognize_clipboard_import() })
                        .await
                    {
                        result = Some(items);
                        break;
                    }
                }
                Ok(result)
            };
            let _ = cx.update_window(main, |_, window, cx| {
                let _ = this.update(cx, |win, cx| {
                    win.finish_snip(generation, result, window, cx)
                });
            });
        })
        .detach();
    }

    fn hide_for_snip(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if !hide_main_for_snip(window) {
            self.show_toast("无法隐藏主窗口，请截图后按 Ctrl+V 添加".into(), cx);
            return false;
        }
        self.async_generation = self.async_generation.wrapping_add(1).max(1);
        self.snip_active = true;
        self.controller.update(cx, |c, cx| {
            c.request_hide_quick_popup(cx);
            c.set_main_visible(false, cx);
        });
        cx.notify();
        true
    }

    fn finish_snip(
        &mut self,
        generation: u64,
        result: Result<Option<Vec<ParsedAccountPreview>>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if generation != self.async_generation {
            return;
        }
        self.snip_active = false;
        self.controller
            .update(cx, |c, cx| c.set_main_visible(true, cx));
        if self.controller.read(cx).status().unlocked {
            match result {
                Ok(Some(previews)) => self.open_add_modal(AddMode::Manual, previews, window, cx),
                Ok(None) => self.focus_handle.focus(window, cx),
                Err(error) => self.show_toast(error, cx),
            }
        }
        restore_main_after_snip(window);
        cx.notify();
    }

    fn reset_ui_on_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.async_generation = self.async_generation.wrapping_add(1).max(1);
        self.snip_active = false;
        self.clipboard_import_pending = false;
        restore_main_after_snip(window);
        self.active_view = AppView::Authenticator;
        self.view_menu_open = false;
        self.overflow_menu_open = false;
        self.fab_open = false;
        self.search_open = false;
        self.search_input.update(cx, |input, cx| input.clear(cx));
        self.selected_id = None;
        self.hovered_card_id = None;
        self.context_menu = None;
        self.close_modal(window, cx);
        self.base64_view
            .update(cx, |v, cx| v.sync_from_controller_session(cx));
        self.controller
            .update(cx, |c, cx| c.set_main_on_auth_view(true, cx));
        let lock_fh = self.lock_screen.read(cx).focus_handle_for_input(cx);
        lock_fh.focus(window, cx);
        cx.notify();
    }

    fn switch_view(&mut self, view: AppView, window: &mut Window, cx: &mut Context<Self>) {
        self.active_view = view;
        self.view_menu_open = false;
        self.overflow_menu_open = false;
        self.fab_open = false;
        self.context_menu = None;
        if view != AppView::Authenticator {
            self.search_open = false;
            self.search_input.update(cx, |input, cx| input.clear(cx));
            self.selected_id = None;
            self.base64_view
                .update(cx, |v, cx| v.sync_from_controller_session(cx));
        }
        self.controller.update(cx, |c, cx| {
            c.set_main_on_auth_view(view == AppView::Authenticator, cx);
        });
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn handle_main_action(
        &mut self,
        action: MainWindowAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self
            .controller
            .update(cx, |c, _| c.take_pending_main_action());
        if !self.controller.read(cx).status().unlocked {
            return;
        }
        self.switch_view(AppView::Authenticator, window, cx);
        match action {
            MainWindowAction::OpenAddAccount => {
                self.open_add_modal(AddMode::Manual, Vec::new(), window, cx);
            }
            MainWindowAction::OpenSettings => {
                self.open_settings_modal(window, cx);
            }
        }
    }

    fn on_focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        if !self.controller.read(cx).status().unlocked
            || self.active_view != AppView::Authenticator
            || self.modal.is_some()
            || self.snip_active
        {
            return;
        }
        self.view_menu_open = false;
        self.overflow_menu_open = false;
        self.fab_open = false;
        self.context_menu = None;
        self.search_open = true;
        let fh = self.search_input.focus_handle(cx);
        fh.focus(window, cx);
        cx.notify();
    }

    fn on_new_account(&mut self, _: &NewAccount, window: &mut Window, cx: &mut Context<Self>) {
        if !self.controller.read(cx).status().unlocked || self.modal.is_some() || self.snip_active {
            return;
        }
        self.view_menu_open = false;
        self.overflow_menu_open = false;
        self.fab_open = false;
        self.context_menu = None;
        self.open_add_modal(AddMode::Manual, Vec::new(), window, cx);
    }

    fn on_lock_vault(&mut self, _: &LockVault, _window: &mut Window, cx: &mut Context<Self>) {
        let status = self.controller.read(cx).status();
        if status.unlocked && status.auth_mode == AuthMode::MasterPassword {
            self.controller.update(cx, |c, cx| c.lock_vault(cx));
        }
    }

    fn on_paste_clipboard_qr(
        &mut self,
        _: &PasteClipboardQr,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.controller.read(cx).status().unlocked
            || self.active_view != AppView::Authenticator
            || self.snip_active
            || self.clipboard_import_pending
        {
            return;
        }
        if let Some(ModalInstance::Add { entity, .. }) = self.modal.as_ref() {
            if entity.read(cx).is_qr_mode() {
                let entity = entity.clone();
                entity.update(cx, |modal, cx| modal.decode_clipboard_qr(cx));
            }
            return;
        }
        if self.modal.is_some() {
            return;
        }
        self.clipboard_import_pending = true;
        self.async_generation = self.async_generation.wrapping_add(1).max(1);
        let generation = self.async_generation;
        self.fab_open = false;
        cx.notify();
        let task = recognize_clipboard(self.controller.read(cx).core_state(), cx);
        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = cx.update_window(window_handle, |_, window, cx| {
                let _ = this.update(cx, |win, cx| {
                    if win.async_generation != generation {
                        return;
                    }
                    win.clipboard_import_pending = false;
                    if !win.controller.read(cx).status().unlocked
                        || win.active_view != AppView::Authenticator
                        || win.modal.is_some()
                    {
                        return;
                    }
                    match res {
                        Ok(previews) => win.open_add_modal(AddMode::Manual, previews, window, cx),
                        Err(err) => win.show_toast(format_error_message(&err), cx),
                    }
                });
            });
        })
        .detach();
    }

    fn on_dismiss_or_hide(
        &mut self,
        _: &DismissOrHide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.snip_active {
            return;
        }
        if self.modal.is_some() {
            self.close_modal(window, cx);
            return;
        }
        if self.context_menu.is_some() {
            self.context_menu = None;
            cx.notify();
            return;
        }
        if self.fab_open {
            self.fab_open = false;
            cx.notify();
            return;
        }
        if self.view_menu_open || self.overflow_menu_open {
            self.view_menu_open = false;
            self.overflow_menu_open = false;
            cx.notify();
            return;
        }
        if self.search_open {
            self.search_open = false;
            self.search_input.update(cx, |input, cx| input.clear(cx));
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    fn on_select_next(&mut self, _: &SelectNext, _window: &mut Window, cx: &mut Context<Self>) {
        if self.active_view != AppView::Authenticator || self.modal.is_some() {
            return;
        }
        let visible = self.filtered_accounts(cx);
        if visible.is_empty() {
            return;
        }
        let next_idx = match &self.selected_id {
            Some(cur) => visible
                .iter()
                .position(|a| &a.id == cur)
                .map(|i| (i + 1).min(visible.len() - 1))
                .unwrap_or(0),
            None => 0,
        };
        self.selected_id = Some(visible[next_idx].id.clone());
        self.scroll_handle
            .scroll_to_item(next_idx, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_select_prev(&mut self, _: &SelectPrev, _window: &mut Window, cx: &mut Context<Self>) {
        if self.active_view != AppView::Authenticator || self.modal.is_some() {
            return;
        }
        let visible = self.filtered_accounts(cx);
        if visible.is_empty() {
            return;
        }
        let prev_idx = match &self.selected_id {
            Some(cur) => visible
                .iter()
                .position(|a| &a.id == cur)
                .map(|i| i.saturating_sub(1))
                .unwrap_or(0),
            None => 0,
        };
        self.selected_id = Some(visible[prev_idx].id.clone());
        self.scroll_handle
            .scroll_to_item(prev_idx, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_activate_selected(
        &mut self,
        _: &ActivateSelected,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_view != AppView::Authenticator || self.modal.is_some() {
            return;
        }
        if let Some(id) = self.selected_id.clone() {
            self.copy_account_otp(&id, cx);
        }
    }

    fn copy_account_otp(&mut self, id: &str, cx: &mut Context<Self>) {
        let res = self
            .controller
            .update(cx, |c, cx| c.copy_account_otp(id, true, cx));
        if let Err(err) = res {
            self.show_toast(format_error_message(&err), cx);
        }
    }

    fn toggle_pin_account(&mut self, account: AccountOtpView, cx: &mut Context<Self>) {
        self.context_menu = None;
        let res = self.controller.update(cx, |c, cx| {
            c.update_account(
                UpdateAccountInput {
                    id: account.id,
                    issuer: account.issuer,
                    name: account.name,
                    note: account.note,
                    pinned: !account.pinned,
                },
                cx,
            )
        });
        if let Err(err) = res {
            self.show_toast(format_error_message(&err), cx);
        }
    }

    fn handle_drop_reorder(
        &mut self,
        dragged: &DragAccount,
        target_id: &str,
        target_pinned: bool,
        cx: &mut Context<Self>,
    ) {
        if dragged.id == target_id || dragged.pinned != target_pinned {
            return;
        }
        let mut ids: Vec<String> = self
            .controller
            .read(cx)
            .accounts()
            .iter()
            .map(|a| a.id.clone())
            .collect();
        let Some(from_idx) = ids.iter().position(|id| id == &dragged.id) else {
            return;
        };
        let Some(to_idx) = ids.iter().position(|id| id == target_id) else {
            return;
        };
        let moved = ids.remove(from_idx);
        ids.insert(to_idx, moved);
        if let Err(err) = self
            .controller
            .update(cx, |c, cx| c.reorder_accounts(ids, cx))
        {
            self.show_toast(format_error_message(&err), cx);
        }
    }

    fn render_context_menu(
        &self,
        menu: &ContextMenuState,
        viewport: gpui::Size<Pixels>,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let account_edit = menu.account.clone();
        let account_pin = menu.account.clone();
        let account_reveal = menu.account.clone();
        let account_del = menu.account.clone();
        let pinned = menu.account.pinned;

        let max_x = (f32::from(viewport.width) - 196.0).max(12.0);
        let max_y = (f32::from(viewport.height) - 180.0).max(56.0);
        let x = f32::from(menu.position.x).clamp(12.0, max_x);
        let y = f32::from(menu.position.y).clamp(56.0, max_y);

        div()
            .id("account-context-menu")
            .absolute()
            .left(px(x))
            .top(px(y))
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
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(context_menu_item(
                "ctx-edit",
                "编辑名称与备注",
                false,
                palette,
                cx.listener(move |this, _, window, cx| {
                    this.context_menu = None;
                    this.open_edit_modal(account_edit.clone(), false, window, cx);
                }),
            ))
            .child(context_menu_item(
                "ctx-pin",
                if pinned {
                    "取消置顶"
                } else {
                    "置顶账号"
                },
                false,
                palette,
                cx.listener(move |this, _, _, cx| {
                    this.toggle_pin_account(account_pin.clone(), cx);
                }),
            ))
            .child(context_menu_item(
                "ctx-reveal",
                "查看密钥 / 导出二维码",
                false,
                palette,
                cx.listener(move |this, _, window, cx| {
                    this.context_menu = None;
                    this.open_edit_modal(account_reveal.clone(), true, window, cx);
                }),
            ))
            .child(div().h(px(1.0)).my(px(2.0)).bg(palette.divider))
            .child(context_menu_item(
                "ctx-delete",
                "删除账号",
                true,
                palette,
                cx.listener(move |this, _, _, cx| {
                    this.context_menu = None;
                    this.modal = Some(ModalInstance::Delete(account_del.clone()));
                    cx.notify();
                }),
            ))
    }

    fn render_active_modal(
        &self,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let modal = self.modal.as_ref()?;
        Some(match modal {
            ModalInstance::Add { entity, .. } => entity.clone().into_any_element(),
            ModalInstance::Edit { entity, .. } => entity.clone().into_any_element(),
            ModalInstance::Settings { entity, .. } => entity.clone().into_any_element(),
            ModalInstance::Delete(account) => {
                let target_id = account.id.clone();
                let ent_cancel = cx.entity();
                let ent_confirm = cx.entity();
                render_confirm_delete_dialog(
                    account,
                    palette,
                    move |_, window, cx| {
                        ent_cancel.update(cx, |win, cx| win.close_modal(window, cx));
                    },
                    move |_, window, cx| {
                        ent_confirm.update(cx, |win, cx| {
                            if let Err(err) = win
                                .controller
                                .update(cx, |c, cx| c.delete_account(&target_id, cx))
                            {
                                win.show_toast(format_error_message(&err), cx);
                            }
                            win.close_modal(window, cx);
                        });
                    },
                )
                .into_any_element()
            }
        })
    }
}

fn context_menu_item(
    id: &'static str,
    label: &'static str,
    danger: bool,
    palette: ThemePalette,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .debug_selector(|| id.into())
        .px(px(10.0))
        .py(px(8.0))
        .rounded(px(8.0))
        .text_size(px(13.0))
        .text_color(if danger {
            palette.warning
        } else {
            palette.text_primary
        })
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if danger {
                palette.warning_bg
            } else {
                palette.surface_hover
            })
        })
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            on_click(ev, window, cx);
        })
        .child(label)
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.controller.read(cx).status().clone();
        let palette = ThemePalette::resolve(status.settings.theme, window.appearance());
        self.search_input
            .update(cx, |input, _| input.set_palette(palette));

        // 1. Corrupted vault recovery screen
        if status.corrupted {
            return div()
                .relative()
                .size_full()
                .bg(palette.bg)
                .child(self.recovery_view.clone())
                .when_some(self.toast_message.clone(), |this, msg| {
                    this.child(md_snackbar(msg, palette))
                })
                .into_any_element();
        }

        // 2. Master password lock screen
        if !status.unlocked {
            return div()
                .relative()
                .size_full()
                .bg(palette.bg)
                .child(self.lock_screen.clone())
                .when_some(self.toast_message.clone(), |this, msg| {
                    this.child(md_snackbar(msg, palette))
                })
                .into_any_element();
        }

        let visible_accounts = self.filtered_accounts(cx);
        let has_query = !self.search_input.read(cx).text().trim().is_empty();
        let privacy_mask = status.settings.privacy_mask;
        let selected_id = self.selected_id.clone();
        let hovered_card_id = self.hovered_card_id.clone();

        let ent_select_view = cx.entity();
        let top_bar = render_top_bar(
            TopBarProps {
                active_view: self.active_view,
                overflow_menu_open: self.overflow_menu_open,
                search_open: self.search_open,
                always_on_top: status.settings.always_on_top,
                search_input: self.search_input.clone(),
                palette,
            },
            TopBarCallbacks {
                on_toggle_view_menu: Box::new(cx.listener(|this, _, _, cx| {
                    this.view_menu_open = !this.view_menu_open;
                    this.overflow_menu_open = false;
                    this.fab_open = false;
                    this.context_menu = None;
                    cx.notify();
                })),
                on_toggle_search: Box::new(cx.listener(|this, _, window, cx| {
                    this.search_open = true;
                    let fh = this.search_input.focus_handle(cx);
                    fh.focus(window, cx);
                    cx.notify();
                })),
                on_clear_search: Box::new(cx.listener(|this, _, window, cx| {
                    this.search_open = false;
                    this.search_input.update(cx, |input, cx| input.clear(cx));
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                })),
                on_toggle_always_on_top: Box::new(cx.listener(|this, _, _, cx| {
                    this.controller
                        .update(cx, |c, cx| c.toggle_always_on_top(cx));
                })),
                on_toggle_overflow: Box::new(cx.listener(|this, _, _, cx| {
                    this.overflow_menu_open = !this.overflow_menu_open;
                    this.view_menu_open = false;
                    this.fab_open = false;
                    this.context_menu = None;
                    cx.notify();
                })),
            },
        );
        let ent_dismiss_menus = cx.entity();
        let top_bar_menus = render_top_bar_menus(
            TopBarMenusProps {
                active_view: self.active_view,
                view_menu_open: self.view_menu_open,
                overflow_menu_open: self.overflow_menu_open,
                can_lock: status.auth_mode == AuthMode::MasterPassword,
                palette,
            },
            TopBarMenusCallbacks {
                on_select_view: Box::new(move |view, _, window, cx| {
                    ent_select_view.update(cx, |this, cx| {
                        this.switch_view(view, window, cx);
                    });
                }),
                on_open_settings: Box::new(cx.listener(|this, _, window, cx| {
                    this.overflow_menu_open = false;
                    this.open_settings_modal(window, cx);
                })),
                on_lock: Box::new(cx.listener(|this, _, _, cx| {
                    this.overflow_menu_open = false;
                    this.controller.update(cx, |c, cx| c.lock_vault(cx));
                })),
                on_dismiss: Box::new(move |_, cx| {
                    ent_dismiss_menus.update(cx, |this, cx| {
                        this.view_menu_open = false;
                        this.overflow_menu_open = false;
                        cx.notify();
                    });
                }),
            },
        );

        let main_entity = cx.entity();
        let body = match self.active_view {
            AppView::Authenticator => {
                if visible_accounts.is_empty() {
                    empty_state_view(
                        has_query,
                        palette,
                        cx.listener(|this, _, window, cx| {
                            this.open_add_modal(AddMode::Manual, Vec::new(), window, cx);
                        }),
                    )
                    .into_any_element()
                } else {
                    let item_count = visible_accounts.len();
                    uniform_list(
                        "account-uniform-list",
                        item_count,
                        move |range: Range<usize>, _window, cx| {
                            let mut rows = Vec::with_capacity(range.len());
                            for idx in range {
                                let acc = visible_accounts[idx].clone();
                                let id_copy = acc.id.clone();
                                let id_hotp = acc.id.clone();
                                let id_hover = acc.id.clone();
                                let id_drop = acc.id.clone();
                                let pinned_drop = acc.pinned;
                                let acc_menu = acc.clone();
                                let acc_ctx = acc.clone();
                                let is_selected = selected_id.as_deref() == Some(acc.id.as_str());
                                let is_hovered =
                                    hovered_card_id.as_deref() == Some(acc.id.as_str());

                                let ent_copy = main_entity.clone();
                                let ent_hotp = main_entity.clone();
                                let ent_menu = main_entity.clone();
                                let ent_ctx = main_entity.clone();
                                let ent_hover = main_entity.clone();
                                let ent_drop = main_entity.clone();
                                let _ = cx;

                                rows.push(render_account_card(
                                    &acc,
                                    idx,
                                    is_selected,
                                    privacy_mask,
                                    is_hovered,
                                    !has_query,
                                    palette,
                                    AccountCardCallbacks {
                                        on_copy: Box::new(move |_, _, cx| {
                                            ent_copy.update(cx, |win, cx| {
                                                win.selected_id = Some(id_copy.clone());
                                                win.copy_account_otp(&id_copy, cx);
                                            });
                                        }),
                                        on_refresh_hotp: Box::new(move |_, _, cx| {
                                            ent_hotp.update(cx, |win, cx| {
                                                if let Err(err) =
                                                    win.controller.update(cx, |c, cx| {
                                                        c.increment_hotp(&id_hotp, cx)
                                                    })
                                                {
                                                    win.show_toast(format_error_message(&err), cx);
                                                }
                                            });
                                        }),
                                        on_open_menu: Box::new(move |ev, _, cx| {
                                            ent_menu.update(cx, |win, cx| {
                                                win.context_menu = Some(ContextMenuState {
                                                    account: acc_menu.clone(),
                                                    position: ev.position(),
                                                });
                                                win.view_menu_open = false;
                                                win.overflow_menu_open = false;
                                                win.fab_open = false;
                                                cx.notify();
                                            });
                                        }),
                                        on_context_menu: Box::new(move |ev, _, cx| {
                                            ent_ctx.update(cx, |win, cx| {
                                                win.context_menu = Some(ContextMenuState {
                                                    account: acc_ctx.clone(),
                                                    position: ev.position,
                                                });
                                                win.view_menu_open = false;
                                                win.overflow_menu_open = false;
                                                win.fab_open = false;
                                                cx.notify();
                                            });
                                        }),
                                        on_hover_change: Box::new(move |hovered, _, cx| {
                                            if privacy_mask {
                                                ent_hover.update(cx, |win, cx| {
                                                    if hovered {
                                                        win.hovered_card_id =
                                                            Some(id_hover.clone());
                                                    } else if win.hovered_card_id.as_deref()
                                                        == Some(id_hover.as_str())
                                                    {
                                                        win.hovered_card_id = None;
                                                    }
                                                    cx.notify();
                                                });
                                            }
                                        }),
                                        on_drop_reorder: Box::new(move |dragged, _, cx| {
                                            ent_drop.update(cx, |win, cx| {
                                                win.handle_drop_reorder(
                                                    dragged,
                                                    &id_drop,
                                                    pinned_drop,
                                                    cx,
                                                );
                                            });
                                        }),
                                    },
                                ));
                            }
                            rows
                        },
                    )
                    .track_scroll(&self.scroll_handle)
                    .flex_1()
                    .w_full()
                    .py(px(6.0))
                    .pb(px(84.0))
                    .into_any_element()
                }
            }
            AppView::Base64 => self.base64_view.clone().into_any_element(),
        };

        let modal_overlay = self.render_active_modal(palette, cx);

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(palette.bg)
            .key_context("MainWindow")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_focus_search))
            .on_action(cx.listener(Self::on_new_account))
            .on_action(cx.listener(Self::on_lock_vault))
            .on_action(cx.listener(Self::on_paste_clipboard_qr))
            .on_action(cx.listener(Self::on_dismiss_or_hide))
            .on_action(cx.listener(Self::on_select_next))
            .on_action(cx.listener(Self::on_select_prev))
            .on_action(cx.listener(Self::on_activate_selected))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.view_menu_open
                        || this.overflow_menu_open
                        || this.fab_open
                        || this.context_menu.is_some()
                    {
                        this.view_menu_open = false;
                        this.overflow_menu_open = false;
                        this.fab_open = false;
                        this.context_menu = None;
                        cx.notify();
                    }
                }),
            )
            .child(top_bar)
            .when_some(status.recovery_notice.clone(), |this, notice| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .px(px(12.0))
                        .py(px(8.0))
                        .bg(palette.warning_bg)
                        .border_b_1()
                        .border_color(palette.divider)
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(12.0))
                                .text_color(palette.warning)
                                .child(notice.message),
                        )
                        .child(md_button(
                            "dismiss-recovery-notice",
                            "知道了",
                            ButtonVariant::Text,
                            false,
                            palette,
                            cx.listener(|this, _, _, cx| {
                                this.controller
                                    .update(cx, |c, cx| c.dismiss_recovery_notice(cx));
                            }),
                        )),
                )
            })
            .child(body)
            .when(self.fab_open || self.context_menu.is_some(), |this| {
                this.child(
                    div()
                        .id("main-menu-backdrop")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.fab_open = false;
                                this.context_menu = None;
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.fab_open = false;
                                this.context_menu = None;
                                cx.notify();
                            }),
                        ),
                )
            })
            .when(
                self.active_view == AppView::Authenticator
                    && self.modal.is_none()
                    && !self.snip_active,
                |this| {
                    let ent_fab = cx.entity();
                    this.child(fab_menu_overlay(
                        self.fab_open,
                        palette,
                        cx.listener(|this, _, _, cx| {
                            this.fab_open = !this.fab_open;
                            this.view_menu_open = false;
                            this.overflow_menu_open = false;
                            this.context_menu = None;
                            cx.notify();
                        }),
                        move |action, _, window, cx| {
                            ent_fab.update(cx, |this, cx| {
                                this.fab_open = false;
                                match action {
                                    FabAction::Add(mode) => {
                                        this.open_add_modal(mode, Vec::new(), window, cx);
                                    }
                                    FabAction::ScreenSnip => {
                                        this.start_screen_snip(window, cx);
                                    }
                                }
                            });
                        },
                    ))
                },
            )
            .when_some(self.context_menu.clone(), |this, menu| {
                this.child(self.render_context_menu(&menu, window.viewport_size(), palette, cx))
            })
            .when_some(top_bar_menus, |this, el| this.child(el))
            .when_some(modal_overlay, |this, el| this.child(el))
            .when_some(self.toast_message.clone(), |this, msg| {
                this.child(md_snackbar(msg, palette))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::app_controller::{Base64Mode, Base64Settings};
    use gpui::{AppContext, TestAppContext};
    use liteauth_core::base64::{Base64Alphabet, Base64DecodeResult};
    use liteauth_core::otp::{OtpAlgorithm, OtpType};
    use liteauth_core::state::AppState;
    use liteauth_core::system::clipboard::{ClipboardBackend, InMemoryClipboardBackend};
    use liteauth_core::vault::crypto::{default_key_protector, KdfParams};
    use liteauth_core::vault::model::AddAccountInput;
    use liteauth_core::vault::storage::VaultStorage;

    fn make_test_state() -> (
        tempfile::TempDir,
        Arc<AppState>,
        Arc<InMemoryClipboardBackend>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let cb = Arc::new(InMemoryClipboardBackend::default());
        let state = Arc::new(
            AppState::new_with_deps(
                VaultStorage::new(dir.path().join("vault.dat")),
                default_key_protector(),
                KdfParams {
                    m_cost_kib: 1_024,
                    t_cost: 1,
                    p_cost: 1,
                },
                cb.clone(),
            )
            .unwrap(),
        );
        (dir, state, cb)
    }

    fn make_menu_test_state() -> (
        tempfile::TempDir,
        Arc<AppState>,
        Arc<InMemoryClipboardBackend>,
    ) {
        let fixture = make_test_state();
        fixture
            .1
            .add_account(AddAccountInput {
                issuer: "Example".into(),
                name: "menu-test".into(),
                note: String::new(),
                secret: "JBSWY3DPEHPK3PXP".into(),
                otp_type: OtpType::Totp,
                algorithm: OtpAlgorithm::Sha1,
                digits: 6,
                period: 30,
                counter: 0,
            })
            .unwrap();
        fixture.2.set_text("clipboard sentinel").unwrap();
        fixture
    }

    #[gpui::test]
    fn main_card_content_is_aligned_with_and_without_notes(cx: &mut TestAppContext) {
        let (_dir, state, _) = make_menu_test_state();
        let pinned = state.list_accounts().unwrap().remove(0);
        state
            .update_account(UpdateAccountInput {
                id: pinned.id,
                issuer: pinned.issuer,
                name: pinned.name,
                note: pinned.note,
                pinned: true,
            })
            .unwrap();
        state
            .add_account(AddAccountInput {
                issuer: "Example".into(),
                name: "long account name ".repeat(4),
                note: "Work account ".repeat(8),
                secret: "JBSWY3DPEHPK3PXP".into(),
                otp_type: OtpType::Hotp,
                algorithm: OtpAlgorithm::Sha1,
                digits: 8,
                period: 30,
                counter: 0,
            })
            .unwrap();
        let controller = cx.new(|cx| AppController::new(state, cx));
        let (_, visual_cx) =
            cx.add_window_view(|window, cx| MainWindow::new(controller, window, cx));
        for (width, height) in [(340.0, 480.0), (380.0, 640.0)] {
            visual_cx.simulate_resize(gpui::size(px(width), px(height)));
            visual_cx.run_until_parked();
            let first = visual_cx.debug_bounds("card-code-0").unwrap();
            let second = visual_cx.debug_bounds("card-code-1").unwrap();
            let title = visual_cx.debug_bounds("card-title-1").unwrap();
            let note = visual_cx.debug_bounds("card-note-1").unwrap();
            let menu = visual_cx.debug_bounds("card-menu-slot-0").unwrap();
            let timer = visual_cx.debug_bounds("card-totp-slot-0").unwrap();
            let refresh = visual_cx.debug_bounds("card-hotp-slot-1").unwrap();
            let first_card = visual_cx.debug_bounds("account-card-0").unwrap();
            let second_card = visual_cx.debug_bounds("account-card-1").unwrap();
            assert_eq!(first_card.size.height, px(94.0));
            assert_eq!(second_card.size.height, px(94.0));
            assert_eq!(second_card.top() - first_card.top(), px(102.0));
            assert_eq!(second.center().y - first.center().y, px(102.0));
            assert_eq!(first.left(), second.left());
            assert_eq!(
                visual_cx.debug_bounds("card-title-0").unwrap().left(),
                first.left()
            );
            assert_eq!(title.left(), second.left());
            assert!(title.bottom() <= second.top());
            assert_eq!(note.left(), second.left());
            assert!(note.top() >= refresh.bottom());
            assert!(note.bottom() <= second_card.bottom() && note.right() <= second_card.right());
            assert_eq!(menu.center().x, timer.center().x);
            assert_eq!(timer.center().x, refresh.center().x);
            assert_eq!(first.center().y, timer.center().y);
            assert_eq!(second.center().y, refresh.center().y);
            assert!(second.right() <= refresh.left());
        }
    }

    #[gpui::test]
    fn fab_menu_mouse_selection_toggle_and_outside_dismissal(cx: &mut TestAppContext) {
        let (_dir, state, cb) = make_menu_test_state();
        let controller = cx.new(|cx| AppController::new(state, cx));
        let (main_win, visual_cx) =
            cx.add_window_view(|window, cx| MainWindow::new(controller.clone(), window, cx));
        visual_cx.run_until_parked();
        let fab = visual_cx.debug_bounds("md3-fab-btn").unwrap().center();
        visual_cx.simulate_click(fab, gpui::Modifiers::none());
        visual_cx.run_until_parked();
        assert!(visual_cx.update(|_, app| main_win.read(app).fab_open));
        visual_cx.simulate_mouse_down(fab, MouseButton::Left, gpui::Modifiers::none());
        visual_cx.run_until_parked();
        assert!(
            visual_cx.update(|_, app| main_win.read(app).fab_open),
            "mousedown prematurely dismissed FAB"
        );
        visual_cx.simulate_mouse_up(fab, MouseButton::Left, gpui::Modifiers::none());
        visual_cx.run_until_parked();
        assert!(!visual_cx.update(|_, app| main_win.read(app).fab_open));

        for selector in ["fab-item-0", "fab-item-1", "fab-item-2", "fab-item-4"] {
            visual_cx.simulate_click(fab, gpui::Modifiers::none());
            visual_cx.run_until_parked();
            let position = visual_cx.debug_bounds(selector).unwrap().center();
            visual_cx.simulate_mouse_down(position, MouseButton::Left, gpui::Modifiers::none());
            visual_cx.run_until_parked();
            assert!(
                visual_cx.update(|_, app| main_win.read(app).fab_open),
                "mousedown removed {selector}"
            );
            visual_cx.simulate_mouse_up(position, MouseButton::Left, gpui::Modifiers::none());
            visual_cx.run_until_parked();
            visual_cx.update(|window, app| {
                assert!(
                    matches!(main_win.read(app).modal, Some(ModalInstance::Add { .. })),
                    "selection did not open {selector}"
                );
                assert!(!main_win.read(app).fab_open);
                main_win.update(app, |win, cx| win.close_modal(window, cx));
            });
            visual_cx.run_until_parked();
        }
        visual_cx.simulate_click(fab, gpui::Modifiers::none());
        visual_cx.run_until_parked();
        visual_cx.simulate_click(gpui::point(px(40.0), px(100.0)), gpui::Modifiers::none());
        visual_cx.run_until_parked();
        assert!(!visual_cx.update(|_, app| main_win.read(app).fab_open));
        assert!(cb
            .get_text()
            .unwrap()
            .is_some_and(|text| text == "clipboard sentinel"));
    }

    #[gpui::test]
    fn account_menu_mouse_selection_and_outside_dismissal_do_not_copy_otp(cx: &mut TestAppContext) {
        let (_dir, state, cb) = make_menu_test_state();
        let controller = cx.new(|cx| AppController::new(state, cx));
        let (main_win, visual_cx) =
            cx.add_window_view(|window, cx| MainWindow::new(controller.clone(), window, cx));
        for selector in ["ctx-edit", "ctx-reveal", "ctx-delete", "ctx-pin"] {
            visual_cx.update(|_, app| {
                let account = controller.read(app).accounts()[0].clone();
                main_win.update(app, |win, cx| {
                    win.context_menu = Some(ContextMenuState {
                        account,
                        position: gpui::point(px(30.0), px(70.0)),
                    });
                    cx.notify();
                });
            });
            visual_cx.run_until_parked();
            let position = visual_cx.debug_bounds(selector).unwrap().center();
            visual_cx.simulate_mouse_down(position, MouseButton::Left, gpui::Modifiers::none());
            visual_cx.run_until_parked();
            assert!(
                visual_cx.update(|_, app| main_win.read(app).context_menu.is_some()),
                "mousedown removed {selector}"
            );
            visual_cx.simulate_mouse_up(position, MouseButton::Left, gpui::Modifiers::none());
            visual_cx.run_until_parked();
            visual_cx.update(|window, app| {
                let win = main_win.read(app);
                assert!(win.context_menu.is_none());
                match selector {
                    "ctx-edit" | "ctx-reveal" => {
                        assert!(matches!(win.modal, Some(ModalInstance::Edit { .. })))
                    }
                    "ctx-delete" => assert!(matches!(win.modal, Some(ModalInstance::Delete(_)))),
                    "ctx-pin" => assert!(controller.read(app).accounts()[0].pinned),
                    _ => unreachable!(),
                }
                main_win.update(app, |win, cx| win.close_modal(window, cx));
            });
            visual_cx.run_until_parked();
            assert!(cb
                .get_text()
                .unwrap()
                .is_some_and(|text| text == "clipboard sentinel"));
        }
        visual_cx.update(|_, app| {
            let account = controller.read(app).accounts()[0].clone();
            main_win.update(app, |win, cx| {
                win.context_menu = Some(ContextMenuState {
                    account,
                    position: gpui::point(px(30.0), px(70.0)),
                });
                cx.notify();
            });
        });
        visual_cx.run_until_parked();
        let width = visual_cx.update(|window, _| window.viewport_size().width);
        visual_cx.simulate_click(
            gpui::point(width - px(40.0), px(100.0)),
            gpui::Modifiers::none(),
        );
        visual_cx.run_until_parked();
        assert!(visual_cx.update(|_, app| main_win.read(app).context_menu.is_none()));
        assert!(cb
            .get_text()
            .unwrap()
            .is_some_and(|text| text == "clipboard sentinel"));
    }

    #[gpui::test]
    fn main_window_search_keyboard_navigation_copy_and_base64_session(cx: &mut TestAppContext) {
        let (_dir, state, cb) = make_test_state();
        state
            .add_account(AddAccountInput {
                issuer: "GitHub".into(),
                name: "alice@example.com".into(),
                note: "work".into(),
                secret: "JBSWY3DPEHPK3PXP".into(),
                otp_type: OtpType::Totp,
                algorithm: OtpAlgorithm::Sha1,
                digits: 6,
                period: 30,
                counter: 0,
            })
            .unwrap();
        state
            .add_account(AddAccountInput {
                issuer: "AWS".into(),
                name: "prod".into(),
                note: "cloud".into(),
                secret: "KRSXG5CTMVRXEZLU".into(),
                otp_type: OtpType::Totp,
                algorithm: OtpAlgorithm::Sha1,
                digits: 6,
                period: 30,
                counter: 0,
            })
            .unwrap();

        let controller = cx.new(|cx| AppController::new(state, cx));
        let (main_win, visual_cx) =
            cx.add_window_view(|window, cx| MainWindow::new(controller.clone(), window, cx));

        visual_cx.update(|window, app| {
            main_win.update(app, |win, cx| {
                assert_eq!(win.filtered_accounts(cx).len(), 2);

                win.on_select_next(&SelectNext, window, cx);
                win.on_activate_selected(&ActivateSelected, window, cx);
                let copied = cb.get_text().unwrap().unwrap();
                assert_eq!(copied.len(), 6);
                assert!(!copied.contains(' '));
            });
        });

        visual_cx.update(|window, app| {
            main_win.update(app, |win, cx| {
                assert!(win.toast_message().unwrap().contains("已复制验证码"));

                win.search_input
                    .update(cx, |input, cx| input.set_text("aws", cx));
                assert_eq!(win.filtered_accounts(cx).len(), 1);
                assert_eq!(win.filtered_accounts(cx)[0].issuer, "AWS");

                // Switch to Base64 view, decode text via clipboard paste, switch away and back -> preserved!
                win.switch_view(AppView::Base64, window, cx);
                assert_eq!(win.active_view(), AppView::Base64);
                assert!(!controller.read(cx).is_clock_active());

                cb.set_text("SGVsbG8sIEdQVUkh").unwrap();
                win.base64_view.update(cx, |b64, cx| {
                    b64.paste_from_clipboard(cx);
                });
                win.switch_view(AppView::Authenticator, window, cx);
                assert!(controller.read(cx).is_clock_active());
                win.switch_view(AppView::Base64, window, cx);
                assert!(matches!(
                    win.base64_view.read(cx).decode_result(),
                    Base64DecodeResult::Ok(ok) if ok.text == "Hello, GPUI!"
                ));
            });
        });
    }

    #[gpui::test]
    fn main_window_base64_encode_copy_restores_session_and_clears_on_lock(cx: &mut TestAppContext) {
        let (_dir, state, cb) = make_test_state();
        let controller = cx.new(|cx| AppController::new(state, cx));
        let (main_win, visual_cx) =
            cx.add_window_view(|window, cx| MainWindow::new(controller.clone(), window, cx));
        let view = visual_cx.update(|window, app| {
            let view = main_win.update(app, |win, cx| {
                win.switch_view(AppView::Base64, window, cx);
                win.base64_view()
            });
            view.update(app, |b64, cx| b64.set_mode(Base64Mode::Encode, cx));
            let input = view.read(app).input_entity();
            input.update(app, |input, cx| input.focus(window, cx));
            view
        });
        visual_cx.run_until_parked();
        visual_cx.simulate_keystrokes("~ ~ ~ ?");

        visual_cx.update(|window, app| {
            view.update(app, |b64, cx| {
                assert_eq!(b64.input_entity().read(cx).text(), "~~~?");
                assert_eq!(b64.encoded_output(), Some("fn5+Pw=="));
                b64.set_alphabet(Base64Alphabet::UrlSafe, cx);
                b64.toggle_padding(cx);
            });
            main_win.update(app, |win, cx| {
                win.switch_view(AppView::Authenticator, window, cx)
            });
        });
        visual_cx.run_until_parked();

        visual_cx.update(|window, app| {
            main_win.update(app, |win, cx| {
                assert_eq!(win.active_view(), AppView::Authenticator);
                win.switch_view(AppView::Base64, window, cx);
                assert_eq!(win.active_view(), AppView::Base64);
            });
            let session = controller.read(app).base64_session();
            assert_eq!(session.raw_input, "~~~?");
            assert_eq!(session.settings.mode, Base64Mode::Encode);
            assert_eq!(session.settings.alphabet, Base64Alphabet::UrlSafe);
            assert!(!session.settings.padded);
            view.update(app, |b64, cx| {
                assert_eq!(b64.input_entity().read(cx).text(), "~~~?");
                assert_eq!(b64.encoded_output(), Some("fn5-Pw"));
                b64.copy_full_output(cx);
            });
            assert_eq!(cb.get_text().unwrap().as_deref(), Some("fn5-Pw"));
            controller.update(app, |c, cx| c.lock_vault(cx));
        });

        visual_cx.update(|_, app| {
            let b64 = view.read(app);
            let controller = controller.read(app);
            assert!(!controller.status().unlocked);
            assert_eq!(main_win.read(app).active_view(), AppView::Authenticator);
            assert!(controller.base64_session().raw_input.is_empty());
            assert_eq!(
                controller.base64_session().settings,
                Base64Settings::default()
            );
            assert!(b64.input_entity().read(app).is_empty());
            assert_eq!(b64.encoded_output(), None);
        });
    }

    #[gpui::test]
    fn main_window_base64_pending_work_cannot_overwrite_new_mode_or_locked_view(
        cx: &mut TestAppContext,
    ) {
        let (_dir, state, cb) = make_test_state();
        let controller = cx.new(|cx| AppController::new(state, cx));
        let (main_win, visual_cx) =
            cx.add_window_view(|window, cx| MainWindow::new(controller.clone(), window, cx));
        // 64 KiB exceeds the view's debounce threshold and decodes to known ASCII.
        let raw = "QUJD".repeat(16 * 1024);
        let decoded = "ABC".repeat(16 * 1024);
        cb.set_text(&raw).unwrap();
        let view = visual_cx.update(|window, app| {
            let view = main_win.update(app, |win, cx| {
                win.switch_view(AppView::Base64, window, cx);
                win.base64_view()
            });
            view.update(app, |b64, cx| {
                b64.set_mode(Base64Mode::Encode, cx);
                b64.paste_from_clipboard(cx);
                assert_eq!(b64.input_entity().read(cx).text(), raw);
                assert_eq!(b64.encoded_output(), None);
            });
            view
        });
        // Stagger the jobs across the 150 ms debounce so the stale result cannot be hidden
        // by the newer job finishing in the same scheduler drain.
        let stagger = Duration::from_millis(100);
        visual_cx.run_until_parked();
        visual_cx.executor().advance_clock(stagger);
        visual_cx.update(|_, app| {
            view.update(app, |b64, cx| {
                assert_eq!(b64.encoded_output(), None);
                b64.set_mode(Base64Mode::Decode, cx);
            });
        });
        visual_cx.executor().advance_clock(stagger);
        visual_cx.update(|window, app| {
            assert_eq!(view.read(app).encoded_output(), None);
            main_win.update(app, |win, cx| {
                win.switch_view(AppView::Authenticator, window, cx);
                win.switch_view(AppView::Base64, window, cx);
            });
        });
        visual_cx.executor().advance_clock(Duration::from_secs(1));
        visual_cx.run_until_parked();

        visual_cx.update(|_, app| {
            view.update(app, |b64, cx| {
                assert!(
                    matches!(b64.decode_result(), Base64DecodeResult::Ok(ok) if ok.text == decoded)
                );
                assert_eq!(b64.encoded_output(), None);
                b64.copy_full_output(cx);
                assert_eq!(cb.get_text().unwrap().as_deref(), Some(decoded.as_str()));
                b64.set_mode(Base64Mode::Encode, cx);
                assert_eq!(b64.encoded_output(), None);
            });
        });
        visual_cx.run_until_parked();
        visual_cx.update(|_, app| controller.update(app, |c, cx| c.lock_vault(cx)));
        visual_cx.executor().advance_clock(Duration::from_secs(1));
        visual_cx.run_until_parked();

        visual_cx.update(|_, app| {
            assert!(!controller.read(app).status().unlocked);
            assert!(controller.read(app).base64_session().raw_input.is_empty());
            let b64 = view.read(app);
            assert!(b64.input_entity().read(app).is_empty());
            assert!(matches!(b64.decode_result(), Base64DecodeResult::Empty));
            assert_eq!(b64.encoded_output(), None);
        });
    }

    #[gpui::test]
    fn main_window_modals_open_and_dismiss_via_escape(cx: &mut TestAppContext) {
        let (_dir, state, _cb) = make_test_state();
        let controller = cx.new(|cx| AppController::new(state, cx));
        let (main_win, visual_cx) =
            cx.add_window_view(|window, cx| MainWindow::new(controller.clone(), window, cx));

        visual_cx.update(|window, app| {
            main_win.update(app, |win, cx| {
                assert!(!win.has_modal());
                win.on_new_account(&NewAccount, window, cx);
                assert!(win.has_modal());
                win.on_dismiss_or_hide(&DismissOrHide, window, cx);
                assert!(!win.has_modal());

                win.open_settings_modal(window, cx);
                assert!(win.has_modal());
                win.on_dismiss_or_hide(&DismissOrHide, window, cx);
                assert!(!win.has_modal());
            });
        });
    }

    #[gpui::test]
    fn main_window_base64_ctrl_v_oversized_paste_shows_toast(cx: &mut TestAppContext) {
        let (_dir, state, _cb) = make_test_state();
        let controller = cx.new(|cx| AppController::new(state, cx));
        let (main_win, visual_cx) =
            cx.add_window_view(|window, cx| MainWindow::new(controller.clone(), window, cx));

        let oversized = "A".repeat(liteauth_core::base64::MAX_BASE64_INPUT_CHARS + 1);
        visual_cx.update(|window, app| {
            main_win.update(app, |win, cx| {
                win.switch_view(AppView::Base64, window, cx);
            });
            app.write_to_clipboard(gpui::ClipboardItem::new_string(oversized));
            let b64_input = main_win.read(app).base64_view.read(app).input_entity();
            b64_input.update(app, |ti, cx| {
                ti.paste_from_clipboard_for_test(window, cx);
            });
        });
        visual_cx.run_until_parked();

        visual_cx.update(|_window, app| {
            let toast = main_win.read(app).toast_message().map(str::to_owned);
            assert!(
                toast
                    .as_deref()
                    .is_some_and(|msg| msg.contains("超过 1 MB 上限")),
                "expected oversized toast, got {toast:?}"
            );
        });
    }

    #[gpui::test]
    fn main_window_base64_encode_rejects_oversized_multibyte_paste(cx: &mut TestAppContext) {
        let (_dir, state, cb) = make_test_state();
        let controller = cx.new(|cx| AppController::new(state, cx));
        let (main_win, visual_cx) =
            cx.add_window_view(|window, cx| MainWindow::new(controller.clone(), window, cx));
        let oversized = "你".repeat(liteauth_core::base64::MAX_BASE64_ENCODE_BYTES / 3 + 1);
        cb.set_text("f").unwrap();
        visual_cx.update(|window, app| {
            let view = main_win.update(app, |win, cx| {
                win.switch_view(AppView::Base64, window, cx);
                win.base64_view()
            });
            view.update(app, |b64, cx| {
                b64.set_mode(Base64Mode::Encode, cx);
                b64.paste_from_clipboard(cx);
                cb.set_text(&oversized).unwrap();
                b64.paste_from_clipboard(cx);
                assert_eq!(b64.encoded_output(), Some("Zg=="));
            });
            app.write_to_clipboard(gpui::ClipboardItem::new_string(oversized));
            view.read(app).input_entity().update(app, |ti, cx| {
                ti.paste_from_clipboard_for_test(window, cx);
            });
        });
        visual_cx.run_until_parked();
        visual_cx.update(|_, app| {
            let main = main_win.read(app);
            let view = main.base64_view().read(app);
            assert_eq!(view.input_entity().read(app).text(), "f");
            assert_eq!(view.encoded_output(), Some("Zg=="));
            assert!(main
                .toast_message()
                .is_some_and(|msg| msg.contains("UTF-8 字节")));
        });
    }

    #[gpui::test]
    fn top_bar_menus_occlude_underlying_account_list_clicks(cx: &mut TestAppContext) {
        let (_dir, state, cb) = make_test_state();
        state
            .add_account(AddAccountInput {
                issuer: "GitHub".into(),
                name: "alice@example.com".into(),
                note: String::new(),
                secret: "JBSWY3DPEHPK3PXP".into(),
                otp_type: OtpType::Totp,
                algorithm: OtpAlgorithm::Sha1,
                digits: 6,
                period: 30,
                counter: 0,
            })
            .unwrap();

        let controller = cx.new(|cx| AppController::new(state, cx));
        let (main_win, visual_cx) =
            cx.add_window_view(|window, cx| MainWindow::new(controller.clone(), window, cx));

        // Open view-switcher dropdown menu and click where the "Base64 解码" item sits over the
        // first account card. Because the menu is mounted above the body with `.occlude()`, the
        // click switches to Base64 view instead of copying the underlying account's OTP.
        visual_cx.update(|_window, app| {
            main_win.update(app, |win, cx| {
                win.view_menu_open = true;
                cx.notify();
            });
        });
        visual_cx.run_until_parked();

        visual_cx.simulate_click(gpui::point(px(100.0), px(102.0)), gpui::Modifiers::none());
        visual_cx.run_until_parked();

        visual_cx.update(|_window, app| {
            assert_eq!(main_win.read(app).active_view(), AppView::Base64);
            assert!(!main_win.read(app).view_menu_open);
            assert!(cb.get_text().unwrap().is_none());
        });

        // Switch back and open the overflow menu; clicking "设置与备份" opens SettingsModal.
        visual_cx.update(|window, app| {
            main_win.update(app, |win, cx| {
                win.switch_view(AppView::Authenticator, window, cx);
                win.overflow_menu_open = true;
                cx.notify();
            });
        });
        visual_cx.run_until_parked();

        let viewport_w = visual_cx.update(|window, _| window.viewport_size().width);
        visual_cx.simulate_click(
            gpui::point(viewport_w - px(80.0), px(72.0)),
            gpui::Modifiers::none(),
        );
        visual_cx.run_until_parked();

        visual_cx.update(|_window, app| {
            assert!(main_win.read(app).has_modal());
            assert!(!main_win.read(app).overflow_menu_open);
        });

        // Close SettingsModal, open view menu via trigger click, then verify clicking the trigger
        // button again cleanly closes it instead of double-toggling, and clicking outside over the
        // account card dismisses without copying the OTP.
        visual_cx.update(|window, app| {
            main_win.update(app, |win, cx| {
                win.close_modal(window, cx);
            });
        });
        visual_cx.run_until_parked();

        visual_cx.simulate_click(gpui::point(px(60.0), px(26.0)), gpui::Modifiers::none());
        visual_cx.run_until_parked();
        visual_cx.update(|_window, app| {
            assert!(main_win.read(app).view_menu_open);
        });

        // Clicking trigger button a second time closes the menu via the occluding backdrop
        visual_cx.simulate_click(gpui::point(px(60.0), px(26.0)), gpui::Modifiers::none());
        visual_cx.run_until_parked();
        visual_cx.update(|_window, app| {
            assert!(!main_win.read(app).view_menu_open);
        });

        // Re-open menu and click outside over the first account card: closes menu, does NOT copy
        visual_cx.simulate_click(gpui::point(px(60.0), px(26.0)), gpui::Modifiers::none());
        visual_cx.run_until_parked();
        visual_cx.simulate_click(
            gpui::point(viewport_w - px(40.0), px(100.0)),
            gpui::Modifiers::none(),
        );
        visual_cx.run_until_parked();
        visual_cx.update(|_window, app| {
            assert!(!main_win.read(app).view_menu_open);
            assert!(cb.get_text().unwrap().is_none());
        });
    }
}
