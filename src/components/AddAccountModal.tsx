import React, { useState } from 'react';
import type {
  AddAccountInput,
  OtpAlgorithm,
  OtpType,
  ParsedAccountPreview,
} from '../types/otp';
import type { AddMode } from './FabMenu';
import {
  formatAccountTitle,
  formatIpcError,
  normalizeSecretPreview,
  validateBase32SecretInput,
} from '../utils/format';
import { CloseIcon } from './Icons';

interface AddAccountModalProps {
  initialMode: AddMode;
  initialPreviews?: ParsedAccountPreview[];
  onClose: () => void;
  onAddSingle: (input: AddAccountInput) => Promise<void>;
  onAddBatch: (inputs: AddAccountInput[]) => Promise<void>;
  onParseUri: (uri: string) => Promise<ParsedAccountPreview[]>;
  onDecodeQrImage: (base64: string) => Promise<ParsedAccountPreview[]>;
  onDecodeClipboardQr: () => Promise<ParsedAccountPreview[]>;
  onImportBackup: (base64: string, passphrase: string, replace: boolean) => Promise<number>;
}

export const AddAccountModal: React.FC<AddAccountModalProps> = ({
  initialMode,
  initialPreviews,
  onClose,
  onAddSingle,
  onAddBatch,
  onParseUri,
  onDecodeQrImage,
  onDecodeClipboardQr,
  onImportBackup,
}) => {
  const singlePreview = initialPreviews?.length === 1 ? initialPreviews[0] : null;
  const [mode, setMode] = useState<AddMode>(
    (initialPreviews?.length ?? 0) > 1 ? 'batch' : singlePreview ? 'manual' : initialMode,
  );
  const [issuer, setIssuer] = useState(singlePreview?.issuer ?? '');
  const [name, setName] = useState(singlePreview?.name ?? '');
  const [secret, setSecret] = useState(singlePreview?.secret ?? '');
  const [note, setNote] = useState('');
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [otpType, setOtpType] = useState<OtpType>(singlePreview?.otp_type ?? 'totp');
  const [algorithm, setAlgorithm] = useState<OtpAlgorithm>(singlePreview?.algorithm ?? 'SHA1');
  const [digits, setDigits] = useState<number>(singlePreview?.digits ?? 6);
  const [period, setPeriod] = useState<number>(singlePreview?.period ?? 30);
  const [counter, setCounter] = useState<number>(singlePreview?.counter ?? 0);

  const [uriText, setUriText] = useState('');
  const [previews, setPreviews] = useState<ParsedAccountPreview[]>(
    (initialPreviews?.length ?? 0) > 1 ? initialPreviews ?? [] : [],
  );
  const [backupBase64, setBackupBase64] = useState('');
  const [backupPassphrase, setBackupPassphrase] = useState('');
  const [replaceExisting, setReplaceExisting] = useState(false);

  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const applyParsedPreviews = (items: ParsedAccountPreview[]) => {
    setError(null);
    if (items.length === 1) {
      const first = items[0];
      setIssuer(first.issuer);
      setName(first.name);
      setSecret(first.secret);
      setOtpType(first.otp_type);
      setAlgorithm(first.algorithm);
      setDigits(first.digits);
      setPeriod(first.period);
      setCounter(first.counter);
      setMode('manual');
    } else {
      setPreviews(items);
      setMode('batch');
    }
  };

  const handleManualSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    if (!name.trim()) {
      setError('请填写自定义账号名称');
      return;
    }
    const secretErr = validateBase32SecretInput(secret);
    if (secretErr) {
      setError(secretErr);
      return;
    }
    const cleanSecret = normalizeSecretPreview(secret);

    setSubmitting(true);
    try {
      await onAddSingle({
        issuer: issuer.trim(),
        name: name.trim(),
        note: note.trim(),
        secret: cleanSecret,
        otp_type: otpType,
        algorithm,
        digits,
        period,
        counter,
      });
      onClose();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleParseUri = async () => {
    setError(null);
    if (!uriText.trim()) {
      setError('请粘贴 otpauth:// 或 otpauth-migration:// 链接');
      return;
    }
    setSubmitting(true);
    try {
      const items = await onParseUri(uriText.trim());
      applyParsedPreviews(items);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleQrFileChange = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) {
      return;
    }
    setError(null);
    setSubmitting(true);
    try {
      const base64 = await readFileAsBase64(file);
      const items = await onDecodeQrImage(base64);
      applyParsedPreviews(items);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleClipboardQr = async () => {
    setError(null);
    setSubmitting(true);
    try {
      const items = await onDecodeClipboardQr();
      applyParsedPreviews(items);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleConfirmBatch = async () => {
    if (previews.length === 0) {
      return;
    }
    setError(null);
    setSubmitting(true);
    try {
      await onAddBatch(
        previews.map((p) => ({
          issuer: p.issuer,
          name: p.name,
          note: '',
          secret: p.secret,
          otp_type: p.otp_type,
          algorithm: p.algorithm,
          digits: p.digits,
          period: p.period,
          counter: p.counter,
        })),
      );
      onClose();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleBackupFileChange = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) {
      return;
    }
    try {
      const base64 = await readFileAsBase64(file);
      setBackupBase64(base64);
      setError(null);
    } catch (err) {
      setError(formatIpcError(err));
    }
  };

  const handleImportBackup = async () => {
    if (!backupBase64 || !backupPassphrase) {
      setError('请选择 .liteauth 备份文件并输入备份口令');
      return;
    }
    setError(null);
    setSubmitting(true);
    try {
      await onImportBackup(backupBase64, backupPassphrase, replaceExisting);
      onClose();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" aria-label="添加 2FA 账号">
      <div className="modal-card">
        <div className="modal-header">
          <h2>添加 2FA 账号</h2>
          <button type="button" className="icon-btn" aria-label="关闭" onClick={onClose}>
            <CloseIcon size={18} />
          </button>
        </div>

        <div className="modal-body">
          <div className="tab-strip" role="tablist">
            {(
              [
                ['manual', '手动'],
                ['uri', '链接'],
                ['qr', '扫码'],
                ['batch', '批量'],
              ] as const
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                role="tab"
                aria-selected={mode === key}
                className={`tab-btn${mode === key ? ' active' : ''}`}
                onClick={() => {
                  setError(null);
                  setMode(key);
                }}
              >
                {label}
              </button>
            ))}
          </div>

          {error && (
            <div className="error-banner" role="alert">
              {error}
            </div>
          )}

          {mode === 'manual' && (
            <form id="manual-add-form" onSubmit={handleManualSubmit} style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
              <div className="field">
                <label htmlFor="add-name">账号名称 / 别名 *</label>
                <input
                  id="add-name"
                  type="text"
                  required
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  placeholder="例如：alice@example.com 或 生产环境"
                />
              </div>

              <div className="field">
                <label htmlFor="add-issuer">发行方 / 服务名（选填）</label>
                <input
                  id="add-issuer"
                  type="text"
                  value={issuer}
                  onChange={(e) => setIssuer(e.target.value)}
                  placeholder="例如：GitHub、Google、AWS"
                />
              </div>

              <div className="field">
                <label htmlFor="add-secret">Base32 密钥 *</label>
                <input
                  id="add-secret"
                  type="text"
                  required
                  autoComplete="off"
                  spellCheck={false}
                  value={secret}
                  onChange={(e) => setSecret(e.target.value)}
                  placeholder="例如：JBSW Y3DP EHPK 3PXP"
                  style={{ fontFamily: 'var(--font-mono)' }}
                />
              </div>

              <div className="field">
                <label htmlFor="add-note">备注（选填）</label>
                <input
                  id="add-note"
                  type="text"
                  value={note}
                  onChange={(e) => setNote(e.target.value)}
                  placeholder="例如：个人主号 / 公司内网"
                />
              </div>

              <button
                type="button"
                className="btn btn-text"
                style={{ alignSelf: 'flex-start', paddingLeft: 0 }}
                onClick={() => setShowAdvanced((prev) => !prev)}
              >
                {showAdvanced ? '收起高级选项 ▴' : '展开高级选项（类型 / 算法 / 位数 / 周期）▾'}
              </button>

              {showAdvanced && (
                <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
                  <div className="field-row">
                    <div className="field">
                      <label htmlFor="add-type">类型</label>
                      <select
                        id="add-type"
                        value={otpType}
                        onChange={(e) => setOtpType(e.target.value as OtpType)}
                      >
                        <option value="totp">基于时间 (TOTP)</option>
                        <option value="hotp">基于计数器 (HOTP)</option>
                      </select>
                    </div>
                    <div className="field">
                      <label htmlFor="add-algo">算法</label>
                      <select
                        id="add-algo"
                        value={algorithm}
                        onChange={(e) => setAlgorithm(e.target.value as OtpAlgorithm)}
                      >
                        <option value="SHA1">SHA1</option>
                        <option value="SHA256">SHA256</option>
                        <option value="SHA512">SHA512</option>
                      </select>
                    </div>
                  </div>

                  <div className="field-row">
                    <div className="field">
                      <label htmlFor="add-digits">验证码位数</label>
                      <select
                        id="add-digits"
                        value={digits}
                        onChange={(e) => setDigits(Number(e.target.value))}
                      >
                        <option value={6}>6 位</option>
                        <option value={8}>8 位</option>
                      </select>
                    </div>
                    {otpType === 'totp' ? (
                      <div className="field">
                        <label htmlFor="add-period">周期（秒）</label>
                        <input
                          id="add-period"
                          type="number"
                          min={1}
                          max={3600}
                          value={period}
                          onChange={(e) => setPeriod(Number(e.target.value))}
                        />
                      </div>
                    ) : (
                      <div className="field">
                        <label htmlFor="add-counter">初始计数器</label>
                        <input
                          id="add-counter"
                          type="number"
                          min={0}
                          value={counter}
                          onChange={(e) => setCounter(Number(e.target.value))}
                        />
                      </div>
                    )}
                  </div>
                </div>
              )}
            </form>
          )}

          {mode === 'uri' && (
            <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
              <div className="field">
                <label htmlFor="add-uri">粘贴 otpauth:// 或 otpauth-migration:// 链接</label>
                <textarea
                  id="add-uri"
                  value={uriText}
                  onChange={(e) => setUriText(e.target.value)}
                  placeholder="otpauth://totp/GitHub:alice@example.com?secret=...&issuer=GitHub"
                />
              </div>
              <button
                type="button"
                className="btn btn-primary"
                disabled={submitting}
                onClick={handleParseUri}
              >
                解析链接
              </button>
            </div>
          )}

          {mode === 'qr' && (
            <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
              <div className="info-box">
                支持本地二维码图片（PNG/JPG/BMP/WebP）或直接读取剪贴板中的二维码截图（也可在主界面直接按 Ctrl+V）。
              </div>
              <div className="field">
                <label htmlFor="add-qr-file">选择二维码图片</label>
                <input
                  id="add-qr-file"
                  type="file"
                  accept="image/png,image/jpeg,image/bmp,image/webp"
                  onChange={handleQrFileChange}
                />
              </div>
              <button
                type="button"
                className="btn btn-secondary"
                disabled={submitting}
                onClick={handleClipboardQr}
              >
                识别剪贴板二维码图片
              </button>
            </div>
          )}

          {mode === 'batch' && (
            <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
              {previews.length > 0 ? (
                <>
                  <div className="info-box">
                    已解析到 <strong>{previews.length}</strong> 个账号，确认后将全部加密保存：
                  </div>
                  <div style={{ maxHeight: 160, overflowY: 'auto', display: 'flex', flexDirection: 'column', gap: 6 }}>
                    {previews.map((item, idx) => (
                      <div key={`${item.issuer}-${item.name}-${idx}`} className="info-box">
                        {formatAccountTitle(item.issuer, item.name)} · {item.otp_type.toUpperCase()} /{' '}
                        {item.digits}位
                      </div>
                    ))}
                  </div>
                  <button
                    type="button"
                    className="btn btn-primary"
                    disabled={submitting}
                    onClick={handleConfirmBatch}
                  >
                    确认导入 {previews.length} 个账号
                  </button>
                </>
              ) : (
                <>
                  <div className="info-box">
                    从 LiteAuth 加密备份文件（<code>.liteauth</code>）恢复，或在「链接 / 扫码」中导入 Google Authenticator 迁移二维码。
                  </div>
                  <div className="field">
                    <label htmlFor="import-backup-file">选择 .liteauth 加密备份文件</label>
                    <input
                      id="import-backup-file"
                      type="file"
                      accept=".liteauth,application/json"
                      onChange={handleBackupFileChange}
                    />
                  </div>
                  <div className="field">
                    <label htmlFor="import-backup-pass">备份口令</label>
                    <input
                      id="import-backup-pass"
                      type="password"
                      value={backupPassphrase}
                      onChange={(e) => setBackupPassphrase(e.target.value)}
                      placeholder="输入导出备份时设置的口令"
                    />
                  </div>
                  <label className="checkbox-row">
                    <span>覆盖现有账号（默认合并去重）</span>
                    <input
                      type="checkbox"
                      checked={replaceExisting}
                      onChange={(e) => setReplaceExisting(e.target.checked)}
                    />
                  </label>
                  <button
                    type="button"
                    className="btn btn-primary"
                    disabled={submitting}
                    onClick={handleImportBackup}
                  >
                    解密并恢复备份
                  </button>
                </>
              )}
            </div>
          )}
        </div>

        <div className="modal-footer">
          <button type="button" className="btn btn-secondary" onClick={onClose}>
            取消
          </button>
          {mode === 'manual' && (
            <button
              type="submit"
              form="manual-add-form"
              className="btn btn-primary"
              disabled={submitting}
            >
              保存账号
            </button>
          )}
        </div>
      </div>
    </div>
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
