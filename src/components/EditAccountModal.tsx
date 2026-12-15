import React, { useRef, useState } from 'react';
import type {
  AccountOtpView,
  AuthMode,
  RevealedAccountSecret,
  UpdateAccountInput,
} from '../types/otp';
import { formatIpcError } from '../utils/format';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { CloseIcon } from './Icons';

interface EditAccountModalProps {
  account: AccountOtpView;
  authMode: AuthMode;
  initialRevealOpen?: boolean;
  onClose: () => void;
  onSave: (input: UpdateAccountInput) => Promise<void>;
  onRevealSecret: (id: string, masterPassword: string | null) => Promise<RevealedAccountSecret>;
}

export const EditAccountModal: React.FC<EditAccountModalProps> = ({
  account,
  authMode,
  initialRevealOpen = false,
  onClose,
  onSave,
  onRevealSecret,
}) => {
  const modalRef = useRef<HTMLDivElement | null>(null);
  useFocusTrap(modalRef);

  const [issuer, setIssuer] = useState(account.issuer);
  const [name, setName] = useState(account.name);
  const [note, setNote] = useState(account.note);
  const [pinned, setPinned] = useState(account.pinned);

  const [revealPromptOpen, setRevealPromptOpen] = useState(initialRevealOpen);
  const [masterPassword, setMasterPassword] = useState('');
  const [revealed, setRevealed] = useState<RevealedAccountSecret | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submitSave = async () => {
    if (submitting) {
      return;
    }
    setError(null);
    if (!issuer.trim() && !name.trim()) {
      setError('发行方与账号名不能同时为空');
      return;
    }
    setSubmitting(true);
    try {
      await onSave({
        id: account.id,
        issuer: issuer.trim(),
        name: name.trim(),
        note: note.trim(),
        pinned,
      });
      onClose();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleSave = (e: React.FormEvent) => {
    e.preventDefault();
    void submitSave();
  };

  const handleConfirmReveal = async () => {
    setError(null);
    setSubmitting(true);
    try {
      const data = await onRevealSecret(
        account.id,
        authMode === 'master_password' ? masterPassword : null,
      );
      setRevealed(data);
      setMasterPassword('');
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" aria-label="编辑账号">
      <div ref={modalRef} className="modal-card" tabIndex={-1}>
        <div className="modal-header">
          <h2>编辑账号</h2>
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

          <form
            id="edit-account-form"
            onSubmit={handleSave}
            style={{ display: 'flex', flexDirection: 'column', gap: 10 }}
          >
            <div className="field">
              <label htmlFor="edit-issuer">发行方 / 服务名</label>
              <input
                id="edit-issuer"
                type="text"
                value={issuer}
                onChange={(e) => setIssuer(e.target.value)}
              />
            </div>

            <div className="field">
              <label htmlFor="edit-name">账号名 / 自定义别名</label>
              <input
                id="edit-name"
                type="text"
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
            </div>

            <div className="field">
              <label htmlFor="edit-note">备注</label>
              <input
                id="edit-note"
                type="text"
                value={note}
                onChange={(e) => setNote(e.target.value)}
              />
            </div>

            <label className="checkbox-row">
              <span>置顶到列表顶部</span>
              <input
                type="checkbox"
                checked={pinned}
                onChange={(e) => setPinned(e.target.checked)}
              />
            </label>
            {/* Hidden submit button enables native Enter-key form submission in multi-input forms */}
            <button type="submit" tabIndex={-1} aria-hidden="true" className="sr-only" />
          </form>

          <div className="settings-section" style={{ borderTop: '1px solid var(--color-divider)', paddingTop: 12 }}>
            <h3 className="settings-section-title">密钥与迁移二维码</h3>
            {!revealPromptOpen && !revealed && (
              <button
                type="button"
                className="btn btn-secondary"
                onClick={() => setRevealPromptOpen(true)}
              >
                查看原始密钥与二维码
              </button>
            )}

            {revealPromptOpen && !revealed && (
              <div className="info-box" style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
                <span>请确认周围环境安全，避免他人窥屏或录屏。</span>
                {authMode === 'master_password' && (
                  <div className="field">
                    <label htmlFor="reveal-master-pw">验证主密码</label>
                    <input
                      id="reveal-master-pw"
                      type="password"
                      value={masterPassword}
                      onChange={(e) => setMasterPassword(e.target.value)}
                      placeholder="输入主密码以确认"
                    />
                  </div>
                )}
                <button
                  type="button"
                  className="btn btn-primary"
                  disabled={submitting}
                  onClick={handleConfirmReveal}
                >
                  确认显示密钥与二维码
                </button>
              </div>
            )}

            {revealed && (
              <div className="qr-preview-box">
                <div className="qr-svg-container">
                  <img
                    src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(revealed.qr_svg)}`}
                    alt="单条账号导出二维码"
                  />
                </div>
                <div className="secret-code-box" data-testid="revealed-secret">
                  {revealed.secret}
                </div>
                <button
                  type="button"
                  className="btn btn-text"
                  onClick={() => {
                    setRevealed(null);
                    setRevealPromptOpen(false);
                  }}
                >
                  隐藏密钥
                </button>
              </div>
            )}
          </div>
        </div>

        <div className="modal-footer">
          <button type="button" className="btn btn-secondary" onClick={onClose}>
            取消
          </button>
          <button
            type="button"
            className="btn btn-primary"
            disabled={submitting}
            onClick={() => void submitSave()}
          >
            保存修改
          </button>
        </div>
      </div>
    </div>
  );
};
