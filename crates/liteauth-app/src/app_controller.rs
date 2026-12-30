use std::sync::Arc;
use std::time::Duration;

use gpui::{App, Context, Entity, EventEmitter, Global, Task};
use liteauth_core::base64::Base64Alphabet;
use liteauth_core::error::{ErrorCode, IpcError};
use liteauth_core::format::{compute_totp_countdown, format_error_message};
use liteauth_core::otp::OtpType;
use liteauth_core::state::{AppState, CopyOtpResult};
use liteauth_core::system::windows_security::is_windows_workstation_locked;
use liteauth_core::vault::model::{
    AccountOtpView, AddAccountInput, AuthMode, BatchImportResult, UpdateAccountInput,
    VaultSettings, VaultStatus,
};
use liteauth_core::vault::service::current_unix_ms;
use zeroize::Zeroize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppView {
    #[default]
    Authenticator,
    Base64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Base64OutputFormat {
    #[default]
    Utf8,
    Hex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Base64Mode {
    #[default]
    Decode,
    Encode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Base64Settings {
    pub mode: Base64Mode,
    pub alphabet: Base64Alphabet,
    pub padded: bool,
    pub output_format: Base64OutputFormat,
    pub pretty_json: bool,
}

impl Default for Base64Settings {
    fn default() -> Self {
        Self {
            mode: Base64Mode::Decode,
            alphabet: Base64Alphabet::Standard,
            padded: true,
            output_format: Base64OutputFormat::Utf8,
            pretty_json: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Base64SessionState {
    pub raw_input: String,
    pub settings: Base64Settings,
}

impl Drop for Base64SessionState {
    fn drop(&mut self) {
        self.raw_input.zeroize();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainWindowAction {
    OpenAddAccount,
    OpenSettings,
}

#[derive(Debug, Clone)]
pub enum AppEvent {
    VaultUpdated,
    VaultLocked,
    VaultUnlocked,
    SettingsChanged(VaultSettings),
    AlwaysOnTopChanged(bool),
    ShowToast(String),
    RequestMainAction(MainWindowAction),
    RequestShowMainWindow,
    RequestHideQuickPopup,
    RequestQuitApp,
}

pub struct GlobalAppController(pub Entity<AppController>);

impl Global for GlobalAppController {}

/// Shared reactive application controller wrapping `liteauth_core::state::AppState`.
/// Owns cached view snapshots, 1 Hz second-aligned OTP clock (paused when hidden/locked),
/// and cross-window event broadcasting.
pub struct AppController {
    state: Arc<AppState>,
    status: VaultStatus,
    accounts: Vec<AccountOtpView>,
    now_ms: u64,
    main_visible: bool,
    main_on_auth_view: bool,
    popup_visible: bool,
    base64_session: Base64SessionState,
    pending_main_action: Option<MainWindowAction>,
    clock_task: Option<Task<()>>,
    monitor_task: Option<Task<()>>,
}

impl EventEmitter<AppEvent> for AppController {}

impl AppController {
    pub fn new(state: Arc<AppState>, cx: &mut Context<Self>) -> Self {
        let now_ms = current_unix_ms();
        let status = state.get_vault_status().unwrap_or_else(|_| VaultStatus {
            initialized: false,
            unlocked: false,
            corrupted: false,
            corruption_message: None,
            recovery_notice: None,
            auth_mode: AuthMode::Dpapi,
            account_count: 0,
            portable_mode: false,
            settings: VaultSettings::default(),
        });
        let accounts = if status.unlocked {
            state.list_accounts().unwrap_or_default()
        } else {
            Vec::new()
        };

        let mut controller = Self {
            state,
            status,
            accounts,
            now_ms,
            main_visible: true,
            main_on_auth_view: true,
            popup_visible: false,
            base64_session: Base64SessionState::default(),
            pending_main_action: None,
            clock_task: None,
            monitor_task: None,
        };
        controller.sync_clock_task(cx);
        controller.start_security_monitor(cx);
        controller
    }

    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalAppController>().0.clone()
    }

    pub fn core_state(&self) -> Arc<AppState> {
        Arc::clone(&self.state)
    }

    pub fn status(&self) -> &VaultStatus {
        &self.status
    }

    pub fn settings(&self) -> &VaultSettings {
        &self.status.settings
    }

    pub fn accounts(&self) -> &[AccountOtpView] {
        &self.accounts
    }

    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }

    pub fn base64_session(&self) -> &Base64SessionState {
        &self.base64_session
    }

    pub fn set_base64_session(&mut self, session: Base64SessionState) {
        self.base64_session = session;
    }

    pub fn take_pending_main_action(&mut self) -> Option<MainWindowAction> {
        self.pending_main_action.take()
    }

    pub fn set_main_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.main_visible == visible {
            return;
        }
        self.main_visible = visible;
        if visible {
            self.sync_vault_state(cx);
        }
        self.sync_clock_task(cx);
    }

    pub fn set_main_on_auth_view(&mut self, on_auth: bool, cx: &mut Context<Self>) {
        if self.main_on_auth_view == on_auth {
            return;
        }
        self.main_on_auth_view = on_auth;
        if on_auth && self.status.unlocked {
            self.refresh_accounts(cx);
        }
        self.sync_clock_task(cx);
    }

    pub fn set_popup_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.popup_visible == visible {
            return;
        }
        self.popup_visible = visible;
        if visible {
            self.sync_vault_state(cx);
        }
        self.sync_clock_task(cx);
    }

    pub fn is_clock_active(&self) -> bool {
        self.status.unlocked
            && !self.status.corrupted
            && ((self.main_visible && self.main_on_auth_view) || self.popup_visible)
    }

    pub fn sync_vault_state(&mut self, cx: &mut Context<Self>) {
        match self.state.get_vault_status() {
            Ok(status) => {
                let was_unlocked = self.status.unlocked;
                self.status = status;
                if self.status.unlocked {
                    self.now_ms = current_unix_ms();
                    self.accounts = self.state.list_accounts().unwrap_or_default();
                } else {
                    self.clear_sensitive_view_state();
                    let _ = self.state.take_pending_lock_broadcast();
                    if was_unlocked {
                        cx.emit(AppEvent::VaultLocked);
                    }
                }
                self.sync_clock_task(cx);
                cx.emit(AppEvent::VaultUpdated);
                cx.notify();
            }
            Err(err) => {
                self.notify_toast(format_error_message(&err), cx);
            }
        }
    }

    pub fn refresh_accounts(&mut self, cx: &mut Context<Self>) {
        if !self.status.unlocked {
            return;
        }
        self.now_ms = current_unix_ms();
        match self.state.list_accounts() {
            Ok(list) => {
                self.accounts = list;
                cx.emit(AppEvent::VaultUpdated);
                cx.notify();
            }
            Err(err) if err.code == ErrorCode::VaultLocked => {
                self.handle_locked_transition(cx);
            }
            Err(err) => {
                self.notify_toast(format_error_message(&err), cx);
            }
        }
    }

    pub fn apply_unlocked_status(&mut self, status: VaultStatus, cx: &mut Context<Self>) {
        self.status = status;
        self.now_ms = current_unix_ms();
        if self.status.unlocked {
            let _ = self.state.take_pending_lock_broadcast();
            self.accounts = self.state.list_accounts().unwrap_or_default();
            self.sync_clock_task(cx);
            cx.emit(AppEvent::SettingsChanged(self.status.settings.clone()));
            cx.emit(AppEvent::VaultUnlocked);
            cx.emit(AppEvent::VaultUpdated);
        }
        cx.notify();
    }

    pub fn lock_vault(&mut self, cx: &mut Context<Self>) {
        match self.state.lock_vault() {
            Ok(status) => {
                self.status = status;
                let _ = self.state.take_pending_lock_broadcast();
                self.clear_sensitive_view_state();
                self.sync_clock_task(cx);
                cx.emit(AppEvent::VaultLocked);
                cx.emit(AppEvent::ShowToast("已锁定密钥库".to_string()));
                cx.notify();
            }
            Err(err) => {
                self.notify_toast(format_error_message(&err), cx);
            }
        }
    }

    pub fn add_account(
        &mut self,
        input: AddAccountInput,
        cx: &mut Context<Self>,
    ) -> Result<AccountOtpView, IpcError> {
        let added = self
            .state
            .add_account(input)
            .map_err(|e| self.check_locked_err(e, cx))?;
        self.sync_vault_state(cx);
        self.notify_toast("已添加 2FA 账号".to_string(), cx);
        Ok(added)
    }

    pub fn add_accounts_batch_detailed(
        &mut self,
        inputs: Vec<AddAccountInput>,
        skip_invalid: bool,
        cx: &mut Context<Self>,
    ) -> Result<BatchImportResult, IpcError> {
        let report = self
            .state
            .add_accounts_batch_detailed(inputs, skip_invalid)
            .map_err(|e| self.check_locked_err(e, cx))?;
        self.sync_vault_state(cx);
        Ok(report)
    }

    pub fn update_account(
        &mut self,
        input: UpdateAccountInput,
        cx: &mut Context<Self>,
    ) -> Result<AccountOtpView, IpcError> {
        let updated = self
            .state
            .update_account(input)
            .map_err(|e| self.check_locked_err(e, cx))?;
        self.sync_vault_state(cx);
        self.notify_toast("已保存账号更改".to_string(), cx);
        Ok(updated)
    }

    pub fn delete_account(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), IpcError> {
        self.state
            .delete_account(id)
            .map_err(|e| self.check_locked_err(e, cx))?;
        self.sync_vault_state(cx);
        self.notify_toast("已删除账号".to_string(), cx);
        Ok(())
    }

    pub fn reorder_accounts(
        &mut self,
        ordered_ids: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Result<(), IpcError> {
        self.state
            .reorder_accounts(ordered_ids)
            .map_err(|e| self.check_locked_err(e, cx))?;
        self.refresh_accounts(cx);
        Ok(())
    }

    pub fn increment_hotp(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Result<AccountOtpView, IpcError> {
        let updated = self
            .state
            .increment_hotp(id)
            .map_err(|e| self.check_locked_err(e, cx))?;
        self.refresh_accounts(cx);
        Ok(updated)
    }

    pub fn copy_account_otp(
        &mut self,
        id: &str,
        show_toast: bool,
        cx: &mut Context<Self>,
    ) -> Result<CopyOtpResult, IpcError> {
        let res = self
            .state
            .copy_account_otp(id)
            .map_err(|e| self.check_locked_err(e, cx))?;
        if show_toast {
            let msg = if res.clear_after_seconds > 0 {
                format!(
                    "已复制验证码（{}秒后自动清空剪贴板）",
                    res.clear_after_seconds
                )
            } else {
                "已复制验证码".to_string()
            };
            self.notify_toast(msg, cx);
        }
        self.refresh_accounts(cx);
        Ok(res)
    }

    pub fn update_settings(
        &mut self,
        settings: VaultSettings,
        cx: &mut Context<Self>,
    ) -> Result<VaultSettings, IpcError> {
        let saved = self
            .state
            .update_settings(settings)
            .map_err(|e| self.check_locked_err(e, cx))?;
        self.status.settings = saved.clone();
        cx.emit(AppEvent::SettingsChanged(saved.clone()));
        cx.emit(AppEvent::VaultUpdated);
        cx.notify();
        Ok(saved)
    }

    pub fn toggle_always_on_top(&mut self, cx: &mut Context<Self>) {
        let mut next = self.status.settings.clone();
        next.always_on_top = !next.always_on_top;
        let enabled = next.always_on_top;
        match self.update_settings(next, cx) {
            Ok(_) => {
                cx.emit(AppEvent::AlwaysOnTopChanged(enabled));
                self.notify_toast(
                    if enabled {
                        "已开启窗口置顶".to_string()
                    } else {
                        "已取消窗口置顶".to_string()
                    },
                    cx,
                );
            }
            Err(err) => self.notify_toast(format_error_message(&err), cx),
        }
    }

    pub fn dismiss_recovery_notice(&mut self, cx: &mut Context<Self>) {
        let _ = self.state.dismiss_recovery_notice();
        self.status.recovery_notice = None;
        cx.emit(AppEvent::VaultUpdated);
        cx.notify();
    }

    pub fn notify_toast(&self, message: String, cx: &mut Context<Self>) {
        cx.emit(AppEvent::ShowToast(message));
    }

    pub fn request_main_action(&mut self, action: MainWindowAction, cx: &mut Context<Self>) {
        self.pending_main_action = Some(action);
        cx.emit(AppEvent::RequestMainAction(action));
    }

    pub fn request_show_main_window(&self, cx: &mut Context<Self>) {
        cx.emit(AppEvent::RequestShowMainWindow);
    }

    pub fn request_hide_quick_popup(&self, cx: &mut Context<Self>) {
        cx.emit(AppEvent::RequestHideQuickPopup);
    }

    pub fn request_quit_app(&self, cx: &mut Context<Self>) {
        cx.emit(AppEvent::RequestQuitApp);
    }

    fn check_locked_err(&mut self, err: IpcError, cx: &mut Context<Self>) -> IpcError {
        if err.code == ErrorCode::VaultLocked {
            self.handle_locked_transition(cx);
        }
        err
    }

    fn clear_sensitive_view_state(&mut self) {
        for acc in &mut self.accounts {
            acc.code.zeroize();
        }
        self.accounts.clear();
        self.base64_session.raw_input.zeroize();
        self.base64_session = Base64SessionState::default();
        self.pending_main_action = None;
    }

    fn handle_locked_transition(&mut self, cx: &mut Context<Self>) {
        let _ = self.state.take_pending_lock_broadcast();
        if let Ok(status) = self.state.get_vault_status() {
            if status.unlocked {
                // Vault was already unlocked again before the stale broadcast arrived; do NOT wipe!
                self.status = status;
                return;
            }
            self.status = status;
        } else {
            self.status.unlocked = false;
        }
        self.clear_sensitive_view_state();
        self.sync_clock_task(cx);
        cx.emit(AppEvent::VaultLocked);
        cx.notify();
    }

    fn sync_clock_task(&mut self, cx: &mut Context<Self>) {
        if !self.is_clock_active() {
            self.clock_task = None;
            return;
        }
        if self.clock_task.is_some() {
            return;
        }

        let task = cx.spawn(async move |this, cx| loop {
            let now_ms = current_unix_ms();
            let sleep_ms = 1_000 - (now_ms % 1_000);
            cx.background_executor()
                .timer(Duration::from_millis(sleep_ms.max(20)))
                .await;

            let keep_running = this
                .update(cx, |controller, cx| {
                    if !controller.is_clock_active() {
                        controller.clock_task = None;
                        return false;
                    }
                    let prev_ms = controller.now_ms;
                    let cur_ms = current_unix_ms();
                    controller.now_ms = cur_ms;

                    let rolled_over = controller.accounts.iter().any(|acc| {
                        if acc.otp_type != OtpType::Totp {
                            return false;
                        }
                        let period_ms = u64::from(acc.period.max(1)) * 1_000;
                        (prev_ms / period_ms) != (cur_ms / period_ms)
                    });

                    if rolled_over {
                        controller.refresh_accounts(cx);
                    } else {
                        for acc in &mut controller.accounts {
                            if acc.otp_type == OtpType::Totp {
                                let (rem, period_ms, expiring) =
                                    compute_totp_countdown(acc.period, cur_ms);
                                acc.remaining_ms = rem;
                                acc.period_ms = period_ms;
                                acc.is_expiring = expiring;
                            }
                        }
                        cx.notify();
                    }
                    true
                })
                .unwrap_or(false);

            if !keep_running {
                break;
            }
        });
        self.clock_task = Some(task);
    }

    fn start_security_monitor(&mut self, cx: &mut Context<Self>) {
        let state = Arc::clone(&self.state);
        let task = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let state_probe = Arc::clone(&state);
            let triggered_lock = cx
                .background_executor()
                .spawn(async move {
                    let locked_by_idle = state_probe.check_and_enforce_idle_lock();
                    let locked_by_session = if !locked_by_idle
                        && state_probe.should_lock_on_windows_lock()
                        && is_windows_workstation_locked()
                    {
                        let _ = state_probe.lock_vault();
                        true
                    } else {
                        false
                    };
                    let pending = state_probe.take_pending_lock_broadcast();
                    locked_by_idle || locked_by_session || pending
                })
                .await;

            if triggered_lock {
                let alive = this
                    .update(cx, |controller, cx| {
                        controller.handle_locked_transition(cx);
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        });
        self.monitor_task = Some(task);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext, TestAppContext};
    use liteauth_core::otp::{OtpAlgorithm, OtpType};
    use liteauth_core::system::clipboard::{ClipboardBackend, InMemoryClipboardBackend};
    use liteauth_core::vault::crypto::{default_key_protector, KdfParams};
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

    #[gpui::test]
    fn app_controller_tracks_clock_activity_and_clears_state_on_lock(cx: &mut TestAppContext) {
        let (_dir, state, cb) = make_test_state();
        let ctrl = cx.new(|cx| AppController::new(state, cx));

        ctrl.update(cx, |c, cx| {
            assert!(c.status().unlocked);
            assert!(c.is_clock_active());

            c.set_main_on_auth_view(false, cx);
            assert!(!c.is_clock_active());

            c.set_popup_visible(true, cx);
            assert!(c.is_clock_active());

            c.set_popup_visible(false, cx);
            c.set_main_on_auth_view(true, cx);
            assert!(c.is_clock_active());

            let added = c
                .add_account(
                    AddAccountInput {
                        issuer: "GitHub".into(),
                        name: "alice@example.com".into(),
                        note: String::new(),
                        secret: "JBSWY3DPEHPK3PXP".into(),
                        otp_type: OtpType::Totp,
                        algorithm: OtpAlgorithm::Sha1,
                        digits: 6,
                        period: 30,
                        counter: 0,
                    },
                    cx,
                )
                .unwrap();
            assert_eq!(c.accounts().len(), 1);

            c.copy_account_otp(&added.id, true, cx).unwrap();
            assert!(cb.get_text().unwrap().is_some());

            c.set_base64_session(Base64SessionState {
                raw_input: "SGVsbG8=".into(),
                settings: Base64Settings {
                    pretty_json: true,
                    ..Default::default()
                },
            });
            c.lock_vault(cx);
            assert!(!c.status().unlocked);
            assert!(!c.is_clock_active());
            assert!(c.accounts().is_empty());
            assert!(c.base64_session().raw_input.is_empty());
            assert!(cb.get_text().unwrap().is_none());
        });
    }
}
