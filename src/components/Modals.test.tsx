import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { AddAccountModal } from './AddAccountModal';
import { SettingsModal } from './SettingsModal';
import { ScreenSnipOverlay } from './ScreenSnipOverlay';
import { DEFAULT_SETTINGS } from '../types/otp';

describe('AddAccountModal', () => {
  it('parses an otpauth:// URI into pre-filled manual form and submits', async () => {
    const user = userEvent.setup();
    const onAddSingle = vi.fn().mockResolvedValue(undefined);
    const onParseUri = vi.fn().mockResolvedValue([
      {
        issuer: 'Google',
        name: 'work@corp.com',
        otp_type: 'totp',
        algorithm: 'SHA256',
        digits: 8,
        period: 60,
        counter: 0,
        secret: 'JBSWY3DPEHPK3PXP',
      },
    ]);

    render(
      <AddAccountModal
        initialMode="uri"
        onClose={vi.fn()}
        onAddSingle={onAddSingle}
        onAddBatch={vi.fn()}
        onParseUri={onParseUri}
        onDecodeQrImage={vi.fn()}
        onDecodeClipboardQr={vi.fn()}
        onImportBackup={vi.fn()}
      />,
    );

    await user.type(
      screen.getByLabelText('粘贴 otpauth:// 或 otpauth-migration:// 链接'),
      'otpauth://totp/Google:work@corp.com?secret=JBSWY3DPEHPK3PXP',
    );
    await user.click(screen.getByRole('button', { name: '解析链接' }));

    expect(await screen.findByDisplayValue('work@corp.com')).toBeInTheDocument();
    expect(screen.getByDisplayValue('Google')).toBeInTheDocument();

    // Open advanced options and verify parsed fields
    await user.click(screen.getByRole('button', { name: /展开高级选项/ }));
    expect(screen.getByLabelText('算法')).toHaveValue('SHA256');
    expect(screen.getByLabelText('验证码位数')).toHaveValue('8');

    await user.click(screen.getByRole('button', { name: '保存账号' }));
    expect(onAddSingle).toHaveBeenCalledWith(
      expect.objectContaining({
        issuer: 'Google',
        name: 'work@corp.com',
        algorithm: 'SHA256',
        digits: 8,
        period: 60,
      }),
    );
  });

  it('imports batch accounts decoded from clipboard QR', async () => {
    const user = userEvent.setup();
    const onAddBatch = vi.fn().mockResolvedValue(undefined);
    const onDecodeClipboardQr = vi.fn().mockResolvedValue([
      {
        issuer: 'GitHub',
        name: 'a',
        otp_type: 'totp',
        algorithm: 'SHA1',
        digits: 6,
        period: 30,
        counter: 0,
        secret: 'JBSWY3DPEHPK3PXP',
      },
      {
        issuer: 'AWS',
        name: 'b',
        otp_type: 'hotp',
        algorithm: 'SHA1',
        digits: 8,
        period: 30,
        counter: 2,
        secret: 'JBSWY3DPEHPK3PXP',
      },
    ]);

    render(
      <AddAccountModal
        initialMode="qr"
        onClose={vi.fn()}
        onAddSingle={vi.fn()}
        onAddBatch={onAddBatch}
        onParseUri={vi.fn()}
        onDecodeQrImage={vi.fn()}
        onDecodeClipboardQr={onDecodeClipboardQr}
        onImportBackup={vi.fn()}
      />,
    );

    await user.click(screen.getByRole('button', { name: '识别剪贴板二维码图片' }));
    expect(await screen.findByText(/GitHub \(a\)/)).toBeInTheDocument();
    expect(screen.getByText(/AWS \(b\)/)).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '确认导入 2 个账号' }));
    expect(onAddBatch).toHaveBeenCalledTimes(1);
    expect(onAddBatch.mock.calls[0][0]).toHaveLength(2);
  });

  it('pre-fills manual form directly when opened with a single QR preview', () => {
    render(
      <AddAccountModal
        initialMode="manual"
        initialPreviews={[
          {
            issuer: 'Cloudflare',
            name: 'ops@example.com',
            otp_type: 'totp',
            algorithm: 'SHA1',
            digits: 6,
            period: 30,
            counter: 0,
            secret: 'JBSWY3DPEHPK3PXP',
          },
        ]}
        onClose={vi.fn()}
        onAddSingle={vi.fn()}
        onAddBatch={vi.fn()}
        onParseUri={vi.fn()}
        onDecodeQrImage={vi.fn()}
        onDecodeClipboardQr={vi.fn()}
        onImportBackup={vi.fn()}
      />,
    );

    expect(screen.getByDisplayValue('Cloudflare')).toBeInTheDocument();
    expect(screen.getByDisplayValue('ops@example.com')).toBeInTheDocument();
    expect(screen.getByDisplayValue('JBSWY3DPEHPK3PXP')).toBeInTheDocument();
  });

  it('shows specific validation messages for invalid Base32 characters vs short secrets', async () => {
    const user = userEvent.setup();
    const onAddSingle = vi.fn().mockResolvedValue(undefined);
    render(
      <AddAccountModal
        initialMode="manual"
        onClose={vi.fn()}
        onAddSingle={onAddSingle}
        onAddBatch={vi.fn()}
        onParseUri={vi.fn()}
        onDecodeQrImage={vi.fn()}
        onDecodeClipboardQr={vi.fn()}
        onImportBackup={vi.fn()}
      />,
    );

    await user.type(screen.getByLabelText('账号名称 / 别名 *'), 'alice');
    await user.type(screen.getByLabelText('Base32 密钥 *'), 'BAD!1089SECRETAA');
    await user.click(screen.getByRole('button', { name: '保存账号' }));
    expect(screen.getByRole('alert')).toHaveTextContent('非法字符');
    expect(onAddSingle).not.toHaveBeenCalled();

    const secretInput = screen.getByLabelText('Base32 密钥 *');
    await user.clear(secretInput);
    await user.type(secretInput, 'JBSWY3DP');
    await user.click(screen.getByRole('button', { name: '保存账号' }));
    expect(screen.getByRole('alert')).toHaveTextContent('密钥太短');
    expect(onAddSingle).not.toHaveBeenCalled();
  });
});

describe('SettingsModal', () => {
  it('validates and updates master password and exports encrypted backup', async () => {
    const user = userEvent.setup();
    const onSetMasterPassword = vi.fn().mockResolvedValue(undefined);
    const onRemoveMasterPassword = vi.fn().mockResolvedValue(undefined);
    const onExportBackup = vi.fn().mockResolvedValue(btoa('encrypted-blob'));
    const onNotify = vi.fn();

    // Stub URL.createObjectURL / revokeObjectURL for jsdom
    const createUrlSpy = vi.fn(() => 'blob:mock');
    const revokeUrlSpy = vi.fn();
    vi.stubGlobal('URL', { ...URL, createObjectURL: createUrlSpy, revokeObjectURL: revokeUrlSpy });

    const { rerender } = render(
      <SettingsModal
        settings={DEFAULT_SETTINGS}
        authMode="dpapi"
        onClose={vi.fn()}
        onSaveSettings={vi.fn().mockResolvedValue(undefined)}
        onSetMasterPassword={onSetMasterPassword}
        onRemoveMasterPassword={onRemoveMasterPassword}
        onExportBackup={onExportBackup}
        onNotify={onNotify}
      />,
    );

    // Mismatch password rejected
    await user.type(screen.getByLabelText('新主密码（≥6位）'), 'abc12345');
    await user.type(screen.getByLabelText('确认新主密码'), 'different');
    await user.click(screen.getByRole('button', { name: '启用主密码' }));
    expect(screen.getByRole('alert')).toHaveTextContent('两次输入的新主密码不一致');

    // Valid master password accepted
    await user.clear(screen.getByLabelText('确认新主密码'));
    await user.type(screen.getByLabelText('确认新主密码'), 'abc12345');
    await user.click(screen.getByRole('button', { name: '启用主密码' }));
    expect(onSetMasterPassword).toHaveBeenCalledWith(null, 'abc12345');

    // Export backup
    await user.type(screen.getByLabelText('备份口令'), 'backup-999');
    await user.type(screen.getByLabelText('确认口令'), 'backup-999');
    await user.click(screen.getByRole('button', { name: '导出 AES-256-GCM 加密备份' }));
    expect(onExportBackup).toHaveBeenCalledWith('backup-999');

    // Switch to master_password mode and remove password
    rerender(
      <SettingsModal
        settings={DEFAULT_SETTINGS}
        authMode="master_password"
        onClose={vi.fn()}
        onSaveSettings={vi.fn().mockResolvedValue(undefined)}
        onSetMasterPassword={onSetMasterPassword}
        onRemoveMasterPassword={onRemoveMasterPassword}
        onExportBackup={onExportBackup}
        onNotify={onNotify}
      />,
    );
    await user.type(screen.getByLabelText('当前主密码'), 'abc12345');
    await user.click(screen.getByRole('button', { name: '关闭主密码' }));
    expect(onRemoveMasterPassword).toHaveBeenCalledWith('abc12345');
  });

  it('displays portable mode banner, disables autostart, and toggles popup preferences', async () => {
    const user = userEvent.setup();
    const onSaveSettings = vi.fn().mockResolvedValue(undefined);

    render(
      <SettingsModal
        settings={DEFAULT_SETTINGS}
        authMode="dpapi"
        portableMode
        onClose={vi.fn()}
        onSaveSettings={onSaveSettings}
        onSetMasterPassword={vi.fn()}
        onRemoveMasterPassword={vi.fn()}
        onExportBackup={vi.fn()}
        onNotify={vi.fn()}
      />,
    );

    expect(screen.getByRole('note')).toHaveTextContent('便携模式（Portable）已启用');
    expect(screen.getByRole('note')).toHaveTextContent('DPAPI');
    expect(screen.getByLabelText(/开机自动静默启动至托盘/)).toBeDisabled();

    await user.click(screen.getByLabelText('浮窗优先显示最近使用账号'));
    await user.click(screen.getByLabelText('互换托盘左右键（左键弹出快捷浮窗）'));
    await user.click(screen.getByRole('button', { name: '保存设置' }));

    expect(onSaveSettings).toHaveBeenCalledWith(
      expect.objectContaining({
        popup_sort_recent: true,
        tray_swap_clicks: true,
      }),
    );
  });
});

describe('ScreenSnipOverlay', () => {
  it('computes scaled screen region on drag and supports cancel', async () => {
    const onSelectRegion = vi.fn().mockResolvedValue(undefined);
    const onCancel = vi.fn();
    render(
      <ScreenSnipOverlay
        preview={{ width: 1000, height: 500, png_base64: '' }}
        onCancel={onCancel}
        onSelectRegion={onSelectRegion}
      />,
    );

    const img = screen.getByAltText('屏幕预览');
    const stage = img.parentElement!;
    vi.spyOn(stage, 'getBoundingClientRect').mockReturnValue({
      left: 0,
      top: 0,
      width: 500,
      height: 250,
      right: 500,
      bottom: 250,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });
    vi.spyOn(img, 'getBoundingClientRect').mockReturnValue({
      left: 0,
      top: 0,
      width: 500,
      height: 250,
      right: 500,
      bottom: 250,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });

    fireEvent.mouseDown(stage, { clientX: 50, clientY: 25 });
    fireEvent.mouseMove(stage, { clientX: 250, clientY: 125 });
    fireEvent.mouseUp(window);

    expect(onSelectRegion).toHaveBeenCalledWith({
      x: 100,
      y: 50,
      width: 400,
      height: 200,
    });

    fireEvent.click(screen.getByRole('button', { name: '取消 (Esc)' }));
    expect(onCancel).toHaveBeenCalled();
  });

  it('clamps letterbox margin drag coordinates accurately inside rendered image bounds', async () => {
    const onSelectRegion = vi.fn().mockResolvedValue(undefined);
    render(
      <ScreenSnipOverlay
        preview={{ width: 1000, height: 500, png_base64: '' }}
        onCancel={vi.fn()}
        onSelectRegion={onSelectRegion}
      />,
    );

    const img = screen.getByAltText('屏幕预览');
    const stage = img.parentElement!;
    vi.spyOn(stage, 'getBoundingClientRect').mockReturnValue({
      left: 0,
      top: 0,
      width: 500,
      height: 450,
      right: 500,
      bottom: 450,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });
    // Image letterboxed vertically at top=100..350
    vi.spyOn(img, 'getBoundingClientRect').mockReturnValue({
      left: 0,
      top: 100,
      width: 500,
      height: 250,
      right: 500,
      bottom: 350,
      x: 0,
      y: 100,
      toJSON: () => ({}),
    });

    // Drag starts inside top letterbox margin (y=20) to y=200 (100px into image)
    fireEvent.mouseDown(stage, { clientX: 50, clientY: 20 });
    fireEvent.mouseMove(stage, { clientX: 150, clientY: 200 });
    fireEvent.mouseUp(window);

    expect(onSelectRegion).toHaveBeenCalledWith({
      x: 100,
      y: 0,
      width: 200,
      height: 200,
    });
  });
});

describe('Modal accessibility, WebKitGTK submit safety, and partial batch import', () => {
  it('submits AddAccountModal via direct click without relying on external form attribute and traps Tab focus', async () => {
    const user = userEvent.setup();
    const onAddSingle = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();

    const trigger = document.createElement('button');
    trigger.textContent = 'Trigger';
    document.body.appendChild(trigger);
    trigger.focus();

    const { unmount } = render(
      <AddAccountModal
        initialMode="manual"
        onClose={onClose}
        onAddSingle={onAddSingle}
        onAddBatch={vi.fn()}
        onParseUri={vi.fn()}
        onDecodeQrImage={vi.fn()}
        onDecodeClipboardQr={vi.fn()}
        onImportBackup={vi.fn()}
      />,
    );

    const dialog = screen.getByRole('dialog', { name: '添加 2FA 账号' });
    // Save button must NOT rely on external `form="..."` attribute (broken on WebKitGTK)
    const saveBtn = screen.getByRole('button', { name: '保存账号' });
    expect(saveBtn).not.toHaveAttribute('form');

    // Tabbing many times stays trapped inside the modal dialog
    for (let i = 0; i < 30; i += 1) {
      await user.tab();
      expect(dialog.contains(document.activeElement)).toBe(true);
    }

    await user.type(screen.getByLabelText('账号名称 / 别名 *'), 'alice@example.com');
    await user.type(screen.getByLabelText('Base32 密钥 *'), 'JBSWY3DPEHPK3PXP');
    await user.click(saveBtn);

    expect(onAddSingle).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);

    unmount();
    expect(trigger).toHaveFocus();
    document.body.removeChild(trigger);
  });

  it('still supports pressing Enter in text inputs to submit AddAccountModal', async () => {
    const user = userEvent.setup();
    const onAddSingle = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();

    render(
      <AddAccountModal
        initialMode="manual"
        onClose={onClose}
        onAddSingle={onAddSingle}
        onAddBatch={vi.fn()}
        onParseUri={vi.fn()}
        onDecodeQrImage={vi.fn()}
        onDecodeClipboardQr={vi.fn()}
        onImportBackup={vi.fn()}
      />,
    );

    await user.type(screen.getByLabelText('账号名称 / 别名 *'), 'bob@example.com');
    await user.type(screen.getByLabelText('Base32 密钥 *'), 'JBSWY3DPEHPK3PXP{Enter}');

    expect(onAddSingle).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('shows skipped invalid migration entries and supports skip-invalid batch import', async () => {
    const user = userEvent.setup();
    const onParseUriDetailed = vi.fn().mockResolvedValue({
      accounts: [
        {
          issuer: 'GitHub',
          name: 'alice',
          otp_type: 'totp',
          algorithm: 'SHA1',
          digits: 6,
          period: 30,
          counter: 0,
          secret: 'JBSWY3DPEHPK3PXP',
        },
      ],
      skipped_invalid: [
        {
          index: 2,
          issuer: 'BrokenCo',
          name: 'bad@example.com',
          reason: 'Migration entry missing secret',
        },
      ],
    });
    const onAddBatchDetailed = vi.fn().mockResolvedValue({
      imported: [],
      duplicate_count: 0,
      skipped_invalid: [],
    });

    render(
      <AddAccountModal
        initialMode="uri"
        onClose={vi.fn()}
        onAddSingle={vi.fn()}
        onAddBatch={vi.fn()}
        onAddBatchDetailed={onAddBatchDetailed}
        onParseUri={vi.fn()}
        onParseUriDetailed={onParseUriDetailed}
        onDecodeQrImage={vi.fn()}
        onDecodeClipboardQr={vi.fn()}
        onImportBackup={vi.fn()}
      />,
    );

    await user.type(
      screen.getByLabelText(/粘贴 otpauth/),
      'otpauth-migration://offline?data=TEST',
    );
    await user.click(screen.getByRole('button', { name: '解析链接' }));

    expect(await screen.findByTestId('batch-skipped-summary')).toHaveTextContent(
      '第 2 条（BrokenCo (bad@example.com)）',
    );
    await user.click(screen.getByLabelText('遇到无效条目时自动跳过并导入其余账号'));
    await user.click(screen.getByRole('button', { name: '确认导入 1 个账号' }));
    expect(onAddBatchDetailed).toHaveBeenCalledWith(expect.any(Array), true);
  });
});
