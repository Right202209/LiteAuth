import React, { useState } from 'react';
import { formatIpcError } from '../utils/format';
import { ShieldKeyIcon } from './Icons';

interface VaultRecoveryViewProps {
  message?: string | null;
  onRecoverFromBackup: (backupBase64: string, passphrase: string) => Promise<void>;
  onResetEmptyVault: () => Promise<void>;
}

export const VaultRecoveryView: React.FC<VaultRecoveryViewProps> = ({
  message,
  onRecoverFromBackup,
  onResetEmptyVault,
}) => {
  const [backupBase64, setBackupBase64] = useState('');
  const [backupFileName, setBackupFileName] = useState('');
  const [passphrase, setPassphrase] = useState('');
  const [confirmReset, setConfirmReset] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handleFileChange = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) {
      return;
    }
    try {
      const b64 = await readFileAsBase64(file);
      setBackupBase64(b64);
      setBackupFileName(file.name);
      setError(null);
    } catch (err) {
      setError(formatIpcError(err));
    }
  };

  const handleRecover = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!backupBase64 || !passphrase) {
      setError('请选择 .liteauth 加密备份文件并输入备份口令');
      return;
    }
    setError(null);
    setBusy(true);
    try {
      await onRecoverFromBackup(backupBase64, passphrase);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setBusy(false);
    }
  };

  const handleReset = async () => {
    if (!confirmReset) {
      setError('请先勾选确认备份损坏文件并重置为空库');
      return;
    }
    setError(null);
    setBusy(true);
    try {
      await onResetEmptyVault();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <main className="recovery-screen" aria-label="密钥库恢复">
      <div className="recovery-card">
        <div className="recovery-head">
          <ShieldKeyIcon size={36} className="top-bar-logo" />
          <h1>本地密钥库数据异常</h1>
          <p>
            {message ||
              '主数据文件 vault.dat 与备份文件 vault.dat.bak 均已损坏或无法解密。原文件将在恢复或重置前自动另存为 .corrupted 备份文件。'}
          </p>
        </div>

        {error && (
          <div className="error-banner" role="alert">
            {error}
          </div>
        )}

        <form className="recovery-section" onSubmit={(e) => void handleRecover(e)}>
          <h2>方式一：从 .liteauth 加密备份恢复</h2>
          <div className="field">
            <label htmlFor="recovery-backup-file">选择 .liteauth 加密备份文件</label>
            <input
              id="recovery-backup-file"
              type="file"
              accept=".liteauth,application/json"
              onChange={(e) => void handleFileChange(e)}
            />
            {backupFileName && <span className="recovery-hint">已选择：{backupFileName}</span>}
          </div>
          <div className="field">
            <label htmlFor="recovery-backup-pass">备份口令</label>
            <input
              id="recovery-backup-pass"
              type="password"
              value={passphrase}
              onChange={(e) => setPassphrase(e.target.value)}
              placeholder="输入导出备份时设置的口令"
            />
          </div>
          <button type="submit" className="btn btn-primary" disabled={busy}>
            {busy ? '正在恢复…' : '解密并恢复密钥库'}
          </button>
        </form>

        <div className="recovery-section">
          <h2>方式二：重置为空密钥库</h2>
          <p className="recovery-hint">
            系统会先将损坏的 vault.dat 与 vault.dat.bak 归档为 .corrupted 文件，再创建全新的空密钥库。
          </p>
          <label className="checkbox-row">
            <span>我已知晓将新建空密钥库（原损坏文件将保留归档）</span>
            <input
              type="checkbox"
              checked={confirmReset}
              onChange={(e) => setConfirmReset(e.target.checked)}
            />
          </label>
          <button
            type="button"
            className="btn btn-danger"
            disabled={busy || !confirmReset}
            onClick={() => void handleReset()}
          >
            归档损坏文件并重置空库
          </button>
        </div>
      </div>
    </main>
  );
};

function readFileAsBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = typeof reader.result === 'string' ? reader.result : '';
      const idx = result.indexOf(';base64,');
      resolve(idx >= 0 ? result.slice(idx + 8) : result);
    };
    reader.onerror = () => reject(new Error('读取文件失败'));
    reader.readAsDataURL(file);
  });
}
