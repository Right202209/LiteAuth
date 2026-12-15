import React, { useRef } from 'react';
import type { AccountOtpView } from '../types/otp';
import { formatAccountTitle } from '../utils/format';
import { useFocusTrap } from '../hooks/useFocusTrap';

interface ConfirmDeleteDialogProps {
  account: AccountOtpView;
  onCancel: () => void;
  onConfirm: () => Promise<void>;
}

export const ConfirmDeleteDialog: React.FC<ConfirmDeleteDialogProps> = ({
  account,
  onCancel,
  onConfirm,
}) => {
  const modalRef = useRef<HTMLDivElement | null>(null);
  useFocusTrap(modalRef);
  const title = formatAccountTitle(account.issuer, account.name);
  return (
    <div className="modal-backdrop" role="alertdialog" aria-modal="true" aria-label="确认删除账号">
      <div ref={modalRef} className="modal-card" tabIndex={-1} style={{ maxWidth: 320 }}>
        <div className="modal-header">
          <h2>删除 2FA 账号？</h2>
        </div>
        <div className="modal-body">
          <p style={{ margin: 0, fontSize: 13 }}>
            确定要永久删除 <strong>{title}</strong> 吗？
          </p>
          <div className="error-banner">
            此操作不可恢复。删除前请确认您已在对应网站解绑 2FA 或留有备份。
          </div>
        </div>
        <div className="modal-footer">
          <button type="button" className="btn btn-secondary" onClick={onCancel}>
            取消
          </button>
          <button type="button" className="btn btn-danger" onClick={onConfirm}>
            确认删除
          </button>
        </div>
      </div>
    </div>
  );
};
