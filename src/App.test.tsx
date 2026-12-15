import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App } from './App';
import type { LiteAuthApi } from './services/api';
import type { AccountOtpView, AddAccountInput, VaultSettings, VaultStatus } from './types/otp';
import { DEFAULT_SETTINGS } from './types/otp';

function createMockApi(initialAccounts: AccountOtpView[] = [], locked = false): {
  api: LiteAuthApi;
  getAccounts: () => AccountOtpView[];
  copiedIds: string[];
} {
  let accounts = initialAccounts.map((a) => ({ ...a }));
  let settings: VaultSettings = { ...DEFAULT_SETTINGS };
  let unlocked = !locked;
  let authMode: 'dpapi' | 'master_password' = locked ? 'master_password' : 'dpapi';
  const copiedIds: string[] = [];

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
      if (authMode === 'master_password' && password !== 'secret123') {
        throw { code: 'WRONG_PASSWORD', message: 'Invalid password' };
      }
      unlocked = true;
      return this.getVaultStatus();
    },
    async lockVault() {
      unlocked = false;
      return this.getVaultStatus();
    },
    async listAccounts() {
      return [...accounts].sort((a, b) => Number(b.pinned) - Number(a.pinned) || a.order - b.order);
    },
    async listQuickAccounts() {
      return this.listAccounts();
    },
    async addAccount(input: AddAccountInput) {
      const created: AccountOtpView = {
        id: `acc-${accounts.length + 1}`,
        issuer: input.issuer,
        name: input.name,
        note: input.note,
        otp_type: input.otp_type,
        algorithm: input.algorithm,
        digits: input.digits,
        period: input.period,
        counter: input.counter,
        pinned: false,
        order: accounts.length,
        last_used_at: 0,
        created_at: 100,
        updated_at: 100,
        code: input.digits === 8 ? '12345678' : '482910',
        remaining_ms: 20_000,
        period_ms: input.period * 1_000,
        is_expiring: false,
      };
      accounts = [...accounts, created];
      return created;
    },
    async addAccountsBatch(inputs) {
      const created: AccountOtpView[] = [];
      for (const inp of inputs) {
        created.push(await this.addAccount(inp));
      }
      return created;
    },
    async updateAccount(input) {
      accounts = accounts.map((a) =>
        a.id === input.id
          ? {
              ...a,
              issuer: input.issuer,
              name: input.name,
              note: input.note,
              pinned: input.pinned,
            }
          : a,
      );
      const found = accounts.find((a) => a.id === input.id);
      if (!found) {
        throw { code: 'ACCOUNT_NOT_FOUND', message: 'Not found' };
      }
      return found;
    },
    async deleteAccount(id) {
      accounts = accounts.filter((a) => a.id !== id);
    },
    async reorderAccounts(orderedIds) {
      const map = new Map(orderedIds.map((id, idx) => [id, idx]));
      accounts = accounts.map((a) => ({ ...a, order: map.get(a.id) ?? a.order }));
    },
    async incrementHotp(id) {
      accounts = accounts.map((a) =>
        a.id === id ? { ...a, counter: a.counter + 1, code: '999888' } : a,
      );
      return accounts.find((a) => a.id === id)!;
    },
    async copyAccountOtp(id) {
      copiedIds.push(id);
      return { copied: true, clear_after_seconds: settings.clipboard_clear_seconds };
    },
    async revealAccountSecret(id) {
      return {
        id,
        secret: 'JBSWY3DPEHPK3PXP',
        otpauth_uri: 'otpauth://totp/GitHub:alice?secret=JBSWY3DPEHPK3PXP',
        qr_svg: '<svg data-testid="qr-svg"></svg>',
      };
    },
    async parseUri(rawUri) {
      if (!rawUri.startsWith('otpauth://')) {
        throw { code: 'INVALID_URI', message: 'Bad URI' };
      }
      return [
        {
          issuer: 'Google',
          name: 'work@corp.com',
          otp_type: 'totp',
          algorithm: 'SHA1',
          digits: 6,
          period: 30,
          counter: 0,
          secret: 'JBSWY3DPEHPK3PXP',
        },
      ];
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
    async cancelScreenSnip() {
      return;
    },
    async setMasterPassword(_cur, _next) {
      authMode = 'master_password';
      return this.getVaultStatus();
    },
    async removeMasterPassword() {
      authMode = 'dpapi';
      return this.getVaultStatus();
    },
    async updateSettings(next) {
      settings = { ...next };
      return { ...settings };
    },
    async setAlwaysOnTop(enabled) {
      settings = { ...settings, always_on_top: enabled };
      return enabled;
    },
    async hideWindow() {
      return;
    },
    async hideQuickPopup() {
      return;
    },
    async openMainWindow() {
      return;
    },
    async quitApp() {
      return;
    },
    async exportBackupBase64() {
      return btoa('{"mock":true}');
    },
    async importBackupBase64() {
      return 1;
    },
    async getSystemClock() {
      return { unix_ms: Date.now() };
    },
  };

  return { api, getAccounts: () => accounts, copiedIds };
}

describe('LiteAuth App flows', () => {
  beforeEach(() => {
    vi.spyOn(Date, 'now').mockReturnValue(60_000); // 30s remaining -> not expiring
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('adds an account manually, formats grouped digits, copies on click without leaking OTP in toast', async () => {
    const user = userEvent.setup();
    const { api, copiedIds } = createMockApi();
    render(<App api={api} />);

    // Empty state appears first
    expect(await screen.findByText('尚未添加 2FA 账号')).toBeInTheDocument();

    // Open FAB menu -> Manual entry
    await user.click(screen.getByRole('button', { name: '添加账号' }));
    await user.click(screen.getByRole('menuitem', { name: '手动输入密钥' }));

    await user.type(screen.getByLabelText('账号名称 / 别名 *'), 'alice@example.com');
    await user.type(screen.getByLabelText('发行方 / 服务名（选填）'), 'GitHub');
    await user.type(screen.getByLabelText('Base32 密钥 *'), 'JBSW Y3DP EHPK 3PXP');
    await user.click(screen.getByRole('button', { name: '保存账号' }));

    expect(await screen.findByText('GitHub (alice@example.com)')).toBeInTheDocument();
    expect(screen.getByText('482 910')).toBeInTheDocument();

    // Click card copies OTP via Rust IPC and shows safe SnackBar (never prints 482910!)
    await user.click(screen.getByTestId('account-card-acc-1'));
    expect(copiedIds).toEqual(['acc-1']);
    const statusBar = await screen.findByRole('status');
    expect(statusBar.textContent).toContain('已复制验证码');
    expect(statusBar.textContent).not.toContain('482910');
    expect(statusBar.textContent).not.toContain('482 910');
  });

  it('turns OTP digits and countdown timer warning red when <= 5 seconds remain', async () => {
    vi.spyOn(Date, 'now').mockReturnValue(86_000); // 4s left in 30s window -> expiring!
    const { api } = createMockApi([
      {
        id: 'a1',
        issuer: 'Google',
        name: 'work@corp.com',
        note: '',
        otp_type: 'totp',
        algorithm: 'SHA1',
        digits: 6,
        period: 30,
        counter: 0,
        pinned: false,
        order: 0,
        last_used_at: 0,
        created_at: 1,
        updated_at: 1,
        code: '905317',
        remaining_ms: 4_000,
        period_ms: 30_000,
        is_expiring: true,
      },
    ]);
    render(<App api={api} />);

    const codeEl = await screen.findByTestId('otp-code-a1');
    expect(codeEl).toHaveTextContent('905 317');
    expect(codeEl).toHaveAttribute('data-expiring', 'true');
    expect(codeEl.className).toContain('expiring');
    expect(screen.getByRole('timer')).toHaveAttribute('data-expiring', 'true');
  });

  it('supports search filtering, renaming, revealing secret, and confirmed deletion', async () => {
    const user = userEvent.setup();
    const { api } = createMockApi([
      {
        id: 'a1',
        issuer: 'GitHub',
        name: 'alice@example.com',
        note: '个人主号',
        otp_type: 'totp',
        algorithm: 'SHA1',
        digits: 6,
        period: 30,
        counter: 0,
        pinned: false,
        order: 0,
        last_used_at: 0,
        created_at: 1,
        updated_at: 1,
        code: '482910',
        remaining_ms: 25_000,
        period_ms: 30_000,
        is_expiring: false,
      },
      {
        id: 'a2',
        issuer: 'AWS',
        name: 'prod',
        note: '生产环境',
        otp_type: 'hotp',
        algorithm: 'SHA1',
        digits: 6,
        period: 30,
        counter: 0,
        pinned: false,
        order: 1,
        last_used_at: 0,
        created_at: 2,
        updated_at: 2,
        code: '114829',
        remaining_ms: 0,
        period_ms: 0,
        is_expiring: false,
      },
    ]);
    render(<App api={api} />);

    expect(await screen.findByText('GitHub (alice@example.com)')).toBeInTheDocument();
    expect(screen.getByText('AWS (prod)')).toBeInTheDocument();

    // Search via search button
    await user.click(screen.getByRole('button', { name: '搜索' }));
    await user.type(screen.getByLabelText('搜索账号'), '生产');
    expect(screen.queryByText('GitHub (alice@example.com)')).not.toBeInTheDocument();
    expect(screen.getByText('AWS (prod)')).toBeInTheDocument();

    // Clear search with Escape
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(await screen.findByText('GitHub (alice@example.com)')).toBeInTheDocument();

    // Refresh HOTP code
    await user.click(screen.getByRole('button', { name: '刷新 AWS (prod) 验证码' }));
    expect(await screen.findByText('999 888')).toBeInTheDocument();

    // Open card menu -> edit & rename (preserves OTP code)
    await user.click(screen.getByRole('button', { name: '操作 GitHub (alice@example.com)' }));
    await user.click(screen.getByRole('menuitem', { name: '编辑名称与备注' }));
    const issuerInput = screen.getByLabelText('发行方 / 服务名');
    await user.clear(issuerInput);
    await user.type(issuerInput, 'GitHub Corp');

    // Reveal secret requires explicit confirmation
    await user.click(screen.getByRole('button', { name: '查看原始密钥与二维码' }));
    await user.click(screen.getByRole('button', { name: '确认显示密钥与二维码' }));
    expect(await screen.findByTestId('revealed-secret')).toHaveTextContent('JBSWY3DPEHPK3PXP');

    await user.click(screen.getByRole('button', { name: '保存修改' }));
    expect(await screen.findByText('GitHub Corp (alice@example.com)')).toBeInTheDocument();
    expect(screen.getByTestId('otp-code-a1')).toHaveTextContent('482 910');

    // Delete requires confirmation dialog
    await user.click(screen.getByRole('button', { name: '操作 GitHub Corp (alice@example.com)' }));
    await user.click(screen.getByRole('menuitem', { name: '删除账号' }));
    expect(screen.getByRole('alertdialog')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '确认删除' }));
    await waitFor(() => {
      expect(screen.queryByText('GitHub Corp (alice@example.com)')).not.toBeInTheDocument();
    });
  });

  it('enforces lock screen authentication and applies dark theme + privacy mask from settings', async () => {
    const user = userEvent.setup();
    const { api } = createMockApi(
      [
        {
          id: 'a1',
          issuer: 'GitHub',
          name: 'alice',
          note: '',
          otp_type: 'totp',
          algorithm: 'SHA1',
          digits: 6,
          period: 30,
          counter: 0,
          pinned: false,
          order: 0,
          last_used_at: 0,
          created_at: 1,
          updated_at: 1,
          code: '482910',
          remaining_ms: 25_000,
          period_ms: 30_000,
          is_expiring: false,
        },
      ],
      true,
    );
    render(<App api={api} />);

    // Locked initially -> wrong password rejected
    expect(await screen.findByText('LiteAuth 已锁定')).toBeInTheDocument();
    await user.type(screen.getByLabelText('主密码'), 'wrong');
    await user.click(screen.getByRole('button', { name: '解锁' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('密码错误');

    // Correct password unlocks
    const pwInput = screen.getByLabelText('主密码');
    await user.clear(pwInput);
    await user.type(pwInput, 'secret123');
    await user.click(screen.getByRole('button', { name: '解锁' }));
    expect(await screen.findByText('GitHub (alice)')).toBeInTheDocument();

    // Open settings -> enable Dark theme & Privacy Mask
    await user.click(screen.getByRole('button', { name: '更多菜单' }));
    await user.click(screen.getByRole('menuitem', { name: '设置与备份' }));
    await user.selectOptions(screen.getByLabelText('主题模式'), 'dark');
    await user.click(screen.getByLabelText('隐私遮罩模式（默认隐藏为 ••• •••）'));
    await user.click(screen.getByRole('button', { name: '保存设置' }));

    await waitFor(() => {
      expect(document.documentElement.getAttribute('data-theme')).toBe('dark');
    });
    expect(screen.getByTestId('otp-code-a1')).toHaveTextContent('••• •••');
  });

  const keyboardAccounts: AccountOtpView[] = [
    {
      id: 'a1',
      issuer: 'GitHub',
      name: 'one',
      note: '',
      otp_type: 'totp',
      algorithm: 'SHA1',
      digits: 6,
      period: 30,
      counter: 0,
      pinned: false,
      order: 0,
      last_used_at: 0,
      created_at: 1,
      updated_at: 1,
      code: '111111',
      remaining_ms: 25_000,
      period_ms: 30_000,
      is_expiring: false,
    },
    {
      id: 'a2',
      issuer: 'AWS',
      name: 'two',
      note: '',
      otp_type: 'totp',
      algorithm: 'SHA1',
      digits: 6,
      period: 30,
      counter: 0,
      pinned: false,
      order: 1,
      last_used_at: 0,
      created_at: 2,
      updated_at: 2,
      code: '222222',
      remaining_ms: 25_000,
      period_ms: 30_000,
      is_expiring: false,
    },
  ];

  it('moves focus with selection and leaves Enter on buttons alone', async () => {
    const user = userEvent.setup();
    const { api, copiedIds } = createMockApi(keyboardAccounts);
    render(<App api={api} />);
    const first = await screen.findByTestId('account-card-a1');
    const second = screen.getByTestId('account-card-a2');
    second.scrollIntoView = vi.fn();
    await user.click(first);
    await user.keyboard('{ArrowDown}{Enter}');
    expect(second).toHaveFocus();
    expect(second.scrollIntoView).toHaveBeenCalledWith({ block: 'nearest' });
    expect(copiedIds).toEqual(['a1', 'a2']);
    const pin = screen.getByRole('button', { name: '窗口置顶' });
    pin.focus();
    await user.keyboard('{Enter}');
    expect(pin).toHaveAttribute('aria-pressed', 'true');
    expect(copiedIds).toHaveLength(2);
  });

  it('refocuses search and only copies visible matches outside IME composition', async () => {
    const user = userEvent.setup();
    const { api, copiedIds } = createMockApi(keyboardAccounts);
    render(<App api={api} />);
    await user.click(await screen.findByTestId('account-card-a1'));
    await user.keyboard('{Control>}f{/Control}');
    const input = screen.getByLabelText('搜索账号');
    await user.type(input, 'AWS');
    fireEvent.keyDown(input, { key: 'Enter', isComposing: true });
    expect(copiedIds).toEqual(['a1']);
    input.blur();
    await user.keyboard('{Enter}{Control>}f{/Control}');
    expect(input).toHaveFocus();
    expect(copiedIds).toEqual(['a1', 'a2']);
    await user.keyboard('{ArrowDown}{Enter}');
    expect(input).toHaveFocus();
    expect(copiedIds).toEqual(['a1', 'a2', 'a2']);
  });

  it('supports keyboard shortcuts, always-on-top toggle, pinning, and drag-and-drop reorder', async () => {
    const user = userEvent.setup();
    const { api, copiedIds, getAccounts } = createMockApi(keyboardAccounts);
    render(<App api={api} />);

    expect(await screen.findByText('GitHub (one)')).toBeInTheDocument();

    // Always-on-top toggle
    const pinBtn = screen.getByRole('button', { name: '窗口置顶' });
    await user.click(pinBtn);
    expect(pinBtn).toHaveAttribute('aria-pressed', 'true');

    // Keyboard navigation: ArrowDown selects first, ArrowDown selects second, Enter copies second
    fireEvent.keyDown(window, { key: 'ArrowDown' });
    fireEvent.keyDown(window, { key: 'ArrowDown' });
    fireEvent.keyDown(window, { key: 'Enter' });
    await waitFor(() => {
      expect(copiedIds).toContain('a2');
    });

    // Drag a2 onto a1 -> reorders a2 ahead of a1
    const card1 = screen.getByTestId('account-card-a1');
    const card2 = screen.getByTestId('account-card-a2');
    fireEvent.dragStart(card2);
    fireEvent.dragOver(card1);
    fireEvent.drop(card1);
    fireEvent.dragEnd(card2);

    await waitFor(() => {
      const ordered = [...getAccounts()].sort((x, y) => x.order - y.order);
      expect(ordered[0].id).toBe('a2');
    });

    // Pin a1 via context menu -> moves a1 to top
    await user.click(screen.getByRole('button', { name: '操作 GitHub (one)' }));
    await user.click(screen.getByRole('menuitem', { name: '置顶此账号' }));
    await waitFor(() => {
      expect(screen.getByLabelText('已置顶')).toBeInTheDocument();
    });

    // Ctrl+N opens add modal, Escape closes it
    fireEvent.keyDown(window, { key: 'n', ctrlKey: true });
    expect(await screen.findByRole('dialog', { name: '添加 2FA 账号' })).toBeInTheDocument();
    fireEvent.keyDown(window, { key: 'Escape' });
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: '添加 2FA 账号' })).not.toBeInTheDocument();
    });

    // Ctrl+F opens search and shows empty search result message
    fireEvent.keyDown(window, { key: 'f', ctrlKey: true });
    await user.type(screen.getByLabelText('搜索账号'), 'zzzz-no-match');
    expect(await screen.findByText('未找到匹配的账号')).toBeInTheDocument();
  });

  it('switches header title between LiteAuth and Base64 decoder view', async () => {
    const user = userEvent.setup();
    const { api } = createMockApi(keyboardAccounts);
    render(<App api={api} />);

    expect(await screen.findByRole('heading', { level: 1 })).toHaveTextContent('LiteAuth');
    expect(screen.getByRole('button', { name: '搜索' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '添加账号' })).toBeInTheDocument();

    // Open title switcher and dismiss with Escape -> restores focus to trigger
    const switcher = screen.getByRole('button', { name: /当前视图：LiteAuth/ });
    await user.click(switcher);
    expect(screen.getByRole('menu', { name: '视图切换菜单' })).toBeInTheDocument();
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.queryByRole('menu', { name: '视图切换菜单' })).not.toBeInTheDocument();
    expect(switcher).toHaveFocus();

    // Open switcher and navigate with ArrowDown + Enter to Base64 解码 view
    await user.click(switcher);
    await user.keyboard('{ArrowDown}{Enter}');

    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('Base64 解码');
    expect(screen.queryByRole('button', { name: '搜索' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '添加账号' })).not.toBeInTheDocument();

    // Ctrl+F / Ctrl+N should not open 2FA search or add modal while in Base64 view
    fireEvent.keyDown(window, { key: 'f', ctrlKey: true });
    expect(screen.queryByLabelText('搜索账号')).not.toBeInTheDocument();
    fireEvent.keyDown(window, { key: 'n', ctrlKey: true });
    expect(screen.queryByRole('dialog', { name: '添加 2FA 账号' })).not.toBeInTheDocument();

    // Decode a Base64 payload inside the switched view
    await user.type(screen.getByLabelText('Base64 输入'), 'SGVsbG8=');
    expect(screen.getByTestId('base64-output')).toHaveTextContent('Hello');

    // Switch back to LiteAuth 2FA list
    await user.click(screen.getByRole('button', { name: /当前视图：Base64 解码/ }));
    await user.click(screen.getByRole('menuitemradio', { name: /LiteAuth/ }));

    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('LiteAuth');
    expect(await screen.findByText('GitHub (one)')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '添加账号' })).toBeInTheDocument();

    // Switch back to Base64 view -> previously entered input is preserved (#13)
    await user.click(screen.getByRole('button', { name: /当前视图：LiteAuth/ }));
    await user.click(screen.getByRole('menuitemradio', { name: /Base64 解码/ }));
    expect(screen.getByLabelText('Base64 输入')).toHaveValue('SGVsbG8=');
    expect(screen.getByTestId('base64-output')).toHaveTextContent('Hello');
  });

  it('virtualizes large account lists so DOM node count stays bounded', async () => {
    const manyAccounts: AccountOtpView[] = Array.from({ length: 250 }, (_, idx) => ({
      id: `acc-${idx}`,
      issuer: `Service-${idx}`,
      name: `user-${idx}@example.com`,
      note: '',
      otp_type: 'totp',
      algorithm: 'SHA1',
      digits: 6,
      period: 30,
      counter: 0,
      pinned: false,
      order: idx,
      last_used_at: 0,
      created_at: 100 + idx,
      updated_at: 100 + idx,
      code: '482910',
      remaining_ms: 20_000,
      period_ms: 30_000,
      is_expiring: false,
    }));

    const { api } = createMockApi(manyAccounts);
    render(<App api={api} />);

    await screen.findByText('Service-0 (user-0@example.com)');
    const renderedCards = screen.getAllByRole('listitem');
    // Must render far fewer than all 250 cards due to virtualization
    expect(renderedCards.length).toBeLessThan(40);
  });

  it('shows VaultRecoveryView when vault is corrupted and supports reset', async () => {
    const user = userEvent.setup();
    const { api } = createMockApi();
    let corrupted = true;
    const recoveryApi: LiteAuthApi = {
      ...api,
      async getVaultStatus() {
        const base = await api.getVaultStatus();
        return {
          ...base,
          unlocked: !corrupted,
          corrupted,
          corruption_message: corrupted ? 'vault.dat 与 .bak 均已损坏' : null,
        };
      },
      async resetCorruptedVault() {
        corrupted = false;
        return this.getVaultStatus();
      },
    };

    render(<App api={recoveryApi} />);
    expect(await screen.findByText('本地密钥库数据异常')).toBeInTheDocument();
    expect(screen.getByText('vault.dat 与 .bak 均已损坏')).toBeInTheDocument();

    const resetBtn = screen.getByRole('button', { name: '归档损坏文件并重置空库' });
    expect(resetBtn).toBeDisabled();
    await user.click(screen.getByLabelText(/我已知晓将新建空密钥库/));
    expect(resetBtn).toBeEnabled();
    await user.click(resetBtn);

    expect(await screen.findByRole('heading', { level: 1 })).toHaveTextContent('LiteAuth');
  });

  it('shows dismissible recovery banner when vault recovered from .bak', async () => {
    const user = userEvent.setup();
    const { api } = createMockApi(keyboardAccounts);
    const dismissSpy = vi.fn().mockResolvedValue(undefined);
    const noticeApi: LiteAuthApi = {
      ...api,
      async getVaultStatus() {
        const base = await api.getVaultStatus();
        return {
          ...base,
          recovery_notice: {
            recovered_at: 1_700_000_000,
            account_count: 2,
            message: '检测到主数据文件 vault.dat 损坏或丢失，已自动从备份文件 (.bak) 恢复 2 个账号。',
          },
        };
      },
      dismissRecoveryNotice: dismissSpy,
    };

    render(<App api={noticeApi} />);
    const banner = await screen.findByTestId('recovery-notice-banner');
    expect(banner).toHaveTextContent('已自动从备份文件 (.bak) 恢复 2 个账号');

    await user.click(screen.getByRole('button', { name: '我知道了' }));
    expect(dismissSpy).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId('recovery-notice-banner')).not.toBeInTheDocument();
  });
});
