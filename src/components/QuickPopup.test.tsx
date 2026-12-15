import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { QuickPopup } from './QuickPopup';
import type { LiteAuthApi, MainWindowAction } from '../services/api';
import type { AccountOtpView, VaultSettings, VaultStatus } from '../types/otp';
import { DEFAULT_SETTINGS } from '../types/otp';

function createPopupMockApi(options?: {
  accounts?: AccountOtpView[];
  locked?: boolean;
  settingsPatch?: Partial<VaultSettings>;
}) {
  let accounts = (options?.accounts ?? []).map((a) => ({ ...a }));
  const settings: VaultSettings = { ...DEFAULT_SETTINGS, ...options?.settingsPatch };
  let unlocked = !(options?.locked ?? false);
  const authMode: 'dpapi' | 'master_password' = options?.locked ? 'master_password' : 'dpapi';

  const copiedIds: string[] = [];
  const openedActions: Array<MainWindowAction | null | undefined> = [];
  const hideQuickPopup = vi.fn().mockResolvedValue(undefined);
  const quitApp = vi.fn().mockResolvedValue(undefined);

  const api: LiteAuthApi = {
    async getVaultStatus(): Promise<VaultStatus> {
      return {
        initialized: true,
        unlocked,
        auth_mode: authMode,
        account_count: accounts.length,
        portable_mode: false,
        settings: { ...settings },
      };
    },
    async unlockVault(password) {
      if (password !== 'secret123') {
        throw { code: 'WRONG_PASSWORD', message: 'Wrong password' };
      }
      unlocked = true;
      return this.getVaultStatus();
    },
    async lockVault() {
      unlocked = false;
      return this.getVaultStatus();
    },
    async listAccounts() {
      return [...accounts];
    },
    async listQuickAccounts() {
      return [...accounts];
    },
    async addAccount() {
      throw new Error('not used');
    },
    async addAccountsBatch() {
      throw new Error('not used');
    },
    async updateAccount() {
      throw new Error('not used');
    },
    async deleteAccount() {},
    async reorderAccounts() {},
    async incrementHotp(id) {
      accounts = accounts.map((a) =>
        a.id === id ? { ...a, counter: a.counter + 1, code: '777666' } : a,
      );
      return accounts.find((a) => a.id === id)!;
    },
    async copyAccountOtp(id) {
      copiedIds.push(id);
      return { copied: true, clear_after_seconds: settings.clipboard_clear_seconds };
    },
    async revealAccountSecret() {
      throw new Error('not used');
    },
    async parseUri() {
      return [];
    },
    async decodeQrImageBase64() {
      return [];
    },
    async decodeQrFromClipboard() {
      return [];
    },
    async beginScreenSnip() {
      return { width: 100, height: 100, png_base64: '' };
    },
    async finishScreenSnip() {
      return [];
    },
    async cancelScreenSnip() {},
    async setMasterPassword() {
      return this.getVaultStatus();
    },
    async removeMasterPassword() {
      return this.getVaultStatus();
    },
    async updateSettings(next) {
      return next;
    },
    async setAlwaysOnTop(enabled) {
      return enabled;
    },
    async hideWindow() {},
    hideQuickPopup,
    async openMainWindow(action) {
      openedActions.push(action);
    },
    quitApp,
    async exportBackupBase64() {
      return '';
    },
    async importBackupBase64() {
      return 0;
    },
    async getSystemClock() {
      return { unix_ms: Date.now() };
    },
  };

  return { api, copiedIds, openedActions, hideQuickPopup, quitApp };
}

const SAMPLE_ACCOUNTS: AccountOtpView[] = [
  {
    id: 'a1',
    issuer: 'GitHub',
    name: 'octocat',
    note: '',
    otp_type: 'totp',
    algorithm: 'SHA1',
    digits: 6,
    period: 30,
    counter: 0,
    pinned: false,
    order: 0,
    last_used_at: 100,
    created_at: 1,
    updated_at: 1,
    code: '123456',
    remaining_ms: 20_000,
    period_ms: 30_000,
    is_expiring: false,
  },
  {
    id: 'a2',
    issuer: 'VPN',
    name: 'corp-hotp',
    note: '',
    otp_type: 'hotp',
    algorithm: 'SHA1',
    digits: 6,
    period: 30,
    counter: 3,
    pinned: false,
    order: 1,
    last_used_at: 500,
    created_at: 2,
    updated_at: 2,
    code: '882104',
    remaining_ms: 0,
    period_ms: 0,
    is_expiring: false,
  },
];

describe('QuickPopup', () => {
  beforeEach(() => {
    vi.spyOn(Date, 'now').mockReturnValue(60_000);
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('ignores IME keys and scrolls keyboard selection into view', async () => {
    const { api, copiedIds } = createPopupMockApi({ accounts: SAMPLE_ACCOUNTS });
    render(<QuickPopup api={api} />);
    const rows = await screen.findAllByRole('option');
    const input = screen.getByLabelText('搜索软件名或账号');
    rows[1].scrollIntoView = vi.fn();
    fireEvent.keyDown(input, { key: 'ArrowDown', isComposing: true });
    fireEvent.keyDown(input, { key: 'Enter', isComposing: true });
    expect(rows[0]).toHaveAttribute('aria-selected', 'true');
    expect(copiedIds).toEqual([]);
    fireEvent.keyDown(input, { key: 'ArrowDown' });
    expect(rows[1]).toHaveAttribute('aria-selected', 'true');
    expect(rows[1].scrollIntoView).toHaveBeenCalledWith({ block: 'nearest' });
  });

  it('filters by issuer, navigates via keyboard, copies OTP and auto-hides popup', async () => {
    const user = userEvent.setup();
    const { api, copiedIds, hideQuickPopup } = createPopupMockApi({ accounts: SAMPLE_ACCOUNTS });

    render(<QuickPopup api={api} />);
    expect(await screen.findByTestId('quick-row-a1')).toBeInTheDocument();

    const searchInput = screen.getByLabelText('搜索软件名或账号');
    await user.type(searchInput, 'github');
    expect(screen.queryByTestId('quick-row-a2')).not.toBeInTheDocument();

    // Press Enter to copy top matched account
    fireEvent.keyDown(searchInput, { key: 'Enter' });
    await waitFor(() => {
      expect(copiedIds).toEqual(['a1']);
    });
    expect(await screen.findByRole('status')).toHaveTextContent('已复制');

    await waitFor(
      () => {
        expect(hideQuickPopup).toHaveBeenCalledTimes(1);
      },
      { timeout: 1_000 },
    );
  });

  it('refreshes HOTP in-place without hiding popup and respects recent-first sorting', async () => {
    const user = userEvent.setup();
    const { api, hideQuickPopup, openedActions, quitApp } = createPopupMockApi({
      accounts: SAMPLE_ACCOUNTS,
      settingsPatch: { popup_sort_recent: true },
    });

    render(<QuickPopup api={api} />);
    const options = await screen.findAllByRole('option');
    // a2 has higher last_used_at (500 > 100), so it appears first
    expect(options[0]).toHaveAttribute('data-testid', 'quick-row-a2');

    // Click HOTP refresh button -> updates code in-place, does NOT hide popup
    const refreshBtn = screen.getByRole('button', { name: '刷新 VPN 验证码' });
    await user.click(refreshBtn);
    expect(await screen.findByTestId('quick-code-a2')).toHaveTextContent('777 666');
    expect(refreshBtn).toBeDisabled();
    expect(hideQuickPopup).not.toHaveBeenCalled();

    // Footer actions
    await user.click(screen.getByRole('button', { name: '+ 添加' }));
    await user.click(screen.getByRole('button', { name: '设置' }));
    await user.click(screen.getByRole('button', { name: '打开主窗口' }));
    await user.click(screen.getByRole('button', { name: '退出' }));
    expect(openedActions).toEqual(['add', 'settings', null]);
    expect(quitApp).toHaveBeenCalledTimes(1);
  });

  it('hides all accounts while locked and unlocks in-place inside the popup', async () => {
    const user = userEvent.setup();
    const { api } = createPopupMockApi({ accounts: SAMPLE_ACCOUNTS, locked: true });

    render(<QuickPopup api={api} />);
    expect(await screen.findByText('LiteAuth 已锁定')).toBeInTheDocument();
    expect(screen.queryByText('GitHub')).not.toBeInTheDocument();
    expect(screen.queryByText('123 456')).not.toBeInTheDocument();

    await user.type(screen.getByLabelText('主密码'), 'secret123');
    await user.click(screen.getByRole('button', { name: '解锁' }));

    expect(await screen.findByTestId('quick-row-a1')).toBeInTheDocument();
    expect(screen.getByTestId('quick-code-a1')).toHaveTextContent('123 456');
  });

  it('masks OTP digits when privacy_mask is enabled', async () => {
    const { api } = createPopupMockApi({
      accounts: SAMPLE_ACCOUNTS,
      settingsPatch: { privacy_mask: true },
    });

    render(<QuickPopup api={api} />);
    expect(await screen.findByTestId('quick-code-a1')).toHaveTextContent('••• •••');
  });

  it('does not hijack Enter on focused buttons and clears unlock password on blur', async () => {
    const user = userEvent.setup();
    const { api, copiedIds } = createPopupMockApi({ accounts: SAMPLE_ACCOUNTS });

    render(<QuickPopup api={api} />);
    expect(await screen.findByTestId('quick-row-a1')).toBeInTheDocument();

    const openMainBtn = screen.getByRole('button', { name: '打开主窗口' });
    openMainBtn.focus();
    fireEvent.keyDown(openMainBtn, { key: 'Enter' });
    expect(copiedIds).toEqual([]);

    // Locked popup clears partially typed password when focus leaves window
    const { api: lockedApi } = createPopupMockApi({ accounts: SAMPLE_ACCOUNTS, locked: true });
    render(<QuickPopup api={lockedApi} />);
    const pwInput = await screen.findByLabelText('主密码');
    await user.type(pwInput, 'partial-pass');
    expect(pwInput).toHaveValue('partial-pass');
    fireEvent(window, new Event('blur'));
    expect(pwInput).toHaveValue('');
  });

  it('immediately transitions to locked view when copy returns VAULT_LOCKED', async () => {
    const { api } = createPopupMockApi({ accounts: SAMPLE_ACCOUNTS });
    api.copyAccountOtp = vi.fn().mockRejectedValue({ code: 'VAULT_LOCKED', message: 'Locked' });

    render(<QuickPopup api={api} />);
    const row = await screen.findByTestId('quick-row-a1');
    fireEvent.click(row);

    expect(await screen.findByText('LiteAuth 已锁定')).toBeInTheDocument();
    expect(screen.queryByTestId('quick-row-a1')).not.toBeInTheDocument();
  });
});
