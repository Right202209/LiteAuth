import React, { useRef, useState } from 'react';
import type { AuthMode, ThemeMode, VaultSettings } from '../types/otp';
import { formatIpcError } from '../utils/format';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { CloseIcon } from './Icons';

interface SettingsModalProps {
  settings: VaultSettings;
  authMode: AuthMode;
  portableMode?: boolean;
  onClose: () => void;
  onSaveSettings: (settings: VaultSettings) => Promise<void>;
  onSetMasterPassword: (currentPassword: string | null, newPassword: string) => Promise<void>;
  onRemoveMasterPassword: (currentPassword: string) => Promise<void>;
  onExportBackup: (passphrase: string) => Promise<string>;
  onNotify: (message: string) => void;
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  settings,
  authMode,
  portableMode = false,
  onClose,
  onSaveSettings,
  onSetMasterPassword,
  onRemoveMasterPassword,
  onExportBackup,
  onNotify,
}) => {
  const modalRef = useRef<HTMLDivElement | null>(null);
  useFocusTrap(modalRef);

  const [draft, setDraft] = useState<VaultSettings>({ ...settings });
  const [currentPw, setCurrentPw] = useState('');
  const [newPw, setNewPw] = useState('');
  const [confirmPw, setConfirmPw] = useState('');
  const [backupPass, setBackupPass] = useState('');
  const [backupPassConfirm, setBackupPassConfirm] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handleSave = async () => {
    setError(null);
    setBusy(true);
    try {
      await onSaveSettings(draft);
      onNotify('设置已保存');
      onClose();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setBusy(false);
    }
  };

  const handleUpdateMasterPassword = async () => {
    setError(null);
    if (newPw.length < 6) {
      setError('主密码长度至少为 6 位');
      return;
    }
    if (newPw !== confirmPw) {
      setError('两次输入的新主密码不一致');
      return;
    }
    setBusy(true);
    try {
      await onSetMasterPassword(authMode === 'master_password' ? currentPw : null, newPw);
      setCurrentPw('');
      setNewPw('');
      setConfirmPw('');
      onNotify(authMode === 'master_password' ? '主密码已更新' : '已启用主密码保护');
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRemoveMasterPassword = async () => {
    if (!currentPw) {
      setError('请输入当前主密码以关闭主密码模式');
      return;
    }
    setError(null);
    setBusy(true);
    try {
      await onRemoveMasterPassword(currentPw);
      setCurrentPw('');
      onNotify('已切回 Windows DPAPI 免密保护');
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setBusy(false);
    }
  };

  const handleExportBackup = async () => {
    setError(null);
    if (backupPass.length < 6) {
      setError('备份口令长度至少为 6 位');
      return;
    }
    if (backupPass !== backupPassConfirm) {
      setError('两次输入的备份口令不一致');
      return;
    }
    setBusy(true);
    try {
      const b64 = await onExportBackup(backupPass);
      triggerFileDownload(b64, `liteauth-backup-${new Date().toISOString().slice(0, 10)}.liteauth`);
      setBackupPass('');
      setBackupPassConfirm('');
      onNotify('已导出加密备份文件');
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" aria-label="设置与备份">
      <div ref={modalRef} className="modal-card" tabIndex={-1}>
        <div className="modal-header">
          <h2>设置与备份</h2>
          <button type="button" className="icon-btn" aria-label="关闭" onClick={onClose}>
            <CloseIcon size={18} />
          </button>
        </div>

        <div className="modal-body">
          {error && (
            <div className="error-banner" role="alert">
              {error}
            </div>
          )}

          {portableMode && (
            <div className="info-box portable-banner" role="note">
              <strong>便携模式（Portable）已启用</strong>：数据保存在程序同级 <code>data/</code> 目录，默认不写入系统开机自启注册表。
              {authMode === 'dpapi' &&
                ' 当前为 Windows DPAPI 本机绑定加密，如需跨电脑携带使用请先开启主密码保护。'}
            </div>
          )}

          <section className="settings-section">
            <h3 className="settings-section-title">外观、托盘与快捷浮窗</h3>
            <div className="field">
              <label htmlFor="set-theme">主题模式</label>
              <select
                id="set-theme"
                value={draft.theme}
                onChange={(e) => setDraft({ ...draft, theme: e.target.value as ThemeMode })}
              >
                <option value="system">跟随 Windows 系统</option>
                <option value="light">浅色模式</option>
                <option value="dark">深色模式</option>
              </select>
            </div>
            <label className="checkbox-row">
              <span>关闭窗口时最小化至系统托盘</span>
              <input
                type="checkbox"
                checked={draft.close_to_tray}
                onChange={(e) => setDraft({ ...draft, close_to_tray: e.target.checked })}
              />
            </label>
            <label className="checkbox-row">
              <span>浮窗优先显示最近使用账号</span>
              <input
                type="checkbox"
                checked={draft.popup_sort_recent}
                onChange={(e) => setDraft({ ...draft, popup_sort_recent: e.target.checked })}
              />
            </label>
            <label className="checkbox-row">
              <span>互换托盘左右键（左键弹出快捷浮窗）</span>
              <input
                type="checkbox"
                checked={draft.tray_swap_clicks}
                onChange={(e) => setDraft({ ...draft, tray_swap_clicks: e.target.checked })}
              />
            </label>
            <label className="checkbox-row">
              <span>开机自动静默启动至托盘{portableMode ? '（便携模式不可用）' : ''}</span>
              <input
                type="checkbox"
                disabled={portableMode}
                checked={!portableMode && draft.autostart}
                onChange={(e) => setDraft({ ...draft, autostart: e.target.checked })}
              />
            </label>
            <div className="field">
              <label htmlFor="set-hotkey">全局唤起快捷键</label>
              <input
                id="set-hotkey"
                type="text"
                value={draft.global_hotkey}
                onChange={(e) => setDraft({ ...draft, global_hotkey: e.target.value })}
                placeholder="Ctrl+Shift+A"
              />
            </div>
          </section>

          <section className="settings-section">
            <h3 className="settings-section-title">隐私与安全</h3>
            <label className="checkbox-row">
              <span>隐私遮罩模式（默认隐藏为 ••• •••）</span>
              <input
                type="checkbox"
                checked={draft.privacy_mask}
                onChange={(e) => setDraft({ ...draft, privacy_mask: e.target.checked })}
              />
            </label>
            <label className="checkbox-row">
              <span>防录屏 / 防截屏保护</span>
              <input
                type="checkbox"
                checked={draft.anti_screen_capture}
                onChange={(e) => setDraft({ ...draft, anti_screen_capture: e.target.checked })}
              />
            </label>
            <label className="checkbox-row">
              <span>Windows 锁屏时自动锁定</span>
              <input
                type="checkbox"
                checked={draft.lock_on_windows_lock}
                onChange={(e) => setDraft({ ...draft, lock_on_windows_lock: e.target.checked })}
              />
            </label>
            <div className="field-row">
              <div className="field">
                <label htmlFor="set-clip-clear">自动清空剪贴板</label>
                <select
                  id="set-clip-clear"
                  value={draft.clipboard_clear_seconds}
                  onChange={(e) =>
                    setDraft({ ...draft, clipboard_clear_seconds: Number(e.target.value) })
                  }
                >
                  <option value={0}>关闭</option>
                  <option value={15}>15 秒后</option>
                  <option value={30}>30 秒后</option>
                  <option value={60}>60 秒后</option>
                </select>
              </div>
              <div className="field">
                <label htmlFor="set-autolock">空闲自动锁定</label>
                <select
                  id="set-autolock"
                  value={draft.auto_lock_minutes}
                  onChange={(e) =>
                    setDraft({ ...draft, auto_lock_minutes: Number(e.target.value) })
                  }
                >
                  <option value={0}>关闭</option>
                  <option value={5}>5 分钟</option>
                  <option value={15}>15 分钟</option>
                  <option value={30}>30 分钟</option>
                </select>
              </div>
            </div>
          </section>

          <section className="settings-section">
            <h3 className="settings-section-title">
              主密码（当前：{authMode === 'master_password' ? 'Argon2id 主密码' : 'Windows DPAPI'}）
            </h3>
            {authMode === 'master_password' && (
              <div className="field">
                <label htmlFor="mp-current">当前主密码</label>
                <input
                  id="mp-current"
                  type="password"
                  value={currentPw}
                  onChange={(e) => setCurrentPw(e.target.value)}
                />
              </div>
            )}
            <div className="field-row">
              <div className="field">
                <label htmlFor="mp-new">新主密码（≥6位）</label>
                <input
                  id="mp-new"
                  type="password"
                  value={newPw}
                  onChange={(e) => setNewPw(e.target.value)}
                />
              </div>
              <div className="field">
                <label htmlFor="mp-confirm">确认新主密码</label>
                <input
                  id="mp-confirm"
                  type="password"
                  value={confirmPw}
                  onChange={(e) => setConfirmPw(e.target.value)}
                />
              </div>
            </div>
            <div style={{ display: 'flex', gap: 8 }}>
              <button
                type="button"
                className="btn btn-secondary"
                disabled={busy}
                onClick={handleUpdateMasterPassword}
              >
                {authMode === 'master_password' ? '修改主密码' : '启用主密码'}
              </button>
              {authMode === 'master_password' && (
                <button
                  type="button"
                  className="btn btn-text"
                  disabled={busy}
                  onClick={handleRemoveMasterPassword}
                >
                  关闭主密码
                </button>
              )}
            </div>
          </section>

          <section className="settings-section">
            <h3 className="settings-section-title">加密备份导出（.liteauth）</h3>
            <div className="field-row">
              <div className="field">
                <label htmlFor="bk-pass">备份口令</label>
                <input
                  id="bk-pass"
                  type="password"
                  value={backupPass}
                  onChange={(e) => setBackupPass(e.target.value)}
                  placeholder="≥6位口令"
                />
              </div>
              <div className="field">
                <label htmlFor="bk-pass-confirm">确认口令</label>
                <input
                  id="bk-pass-confirm"
                  type="password"
                  value={backupPassConfirm}
                  onChange={(e) => setBackupPassConfirm(e.target.value)}
                />
              </div>
            </div>
            <button
              type="button"
              className="btn btn-secondary"
              disabled={busy}
              onClick={handleExportBackup}
            >
              导出 AES-256-GCM 加密备份
            </button>
          </section>

          <section className="settings-section">
            <h3 className="settings-section-title">系统时间同步说明</h3>
            <div className="info-box">
              LiteAuth 为纯离线客户端，TOTP 验证码依赖本地 Windows 系统时间（当前 UTC：
              {new Date().toISOString().replace('T', ' ').slice(0, 19)}）。如验证码不被服务端接受，请在 Windows「日期和时间」设置中点击「立即同步」。
            </div>
          </section>
        </div>

        <div className="modal-footer">
          <button type="button" className="btn btn-secondary" onClick={onClose}>
            关闭
          </button>
          <button type="button" className="btn btn-primary" disabled={busy} onClick={handleSave}>
            保存设置
          </button>
        </div>
      </div>
    </div>
  );
};

function triggerFileDownload(base64: string, filename: string): void {
  const binary = window.atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  const blob = new Blob([bytes], { type: 'application/octet-stream' });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = filename;
  anchor.style.display = 'none';
  document.body.appendChild(anchor);
  anchor.click();
  document.body.removeChild(anchor);
  // Defer revocation so asynchronous WebView2 download initiation can complete cleanly
  window.setTimeout(() => URL.revokeObjectURL(url), 1_000);
}
