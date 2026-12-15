import React, { useState } from 'react';
import type { AccountOtpView } from '../types/otp';
import { computeCountdown } from '../hooks/useOtpClock';
import { formatAccountTitle, formatOtpCode } from '../utils/format';
import { CountdownTimer } from './CountdownTimer';
import { MoreVertIcon, PinIcon, RefreshIcon } from './Icons';

interface AccountCardProps {
  account: AccountOtpView;
  nowMs: number;
  selected: boolean;
  privacyMask: boolean;
  draggableEnabled: boolean;
  isDragging: boolean;
  isDragOver: boolean;
  onSelect: () => void;
  onCopy: () => void;
  onIncrementHotp: () => void;
  onOpenContextMenu: (x: number, y: number) => void;
  onDragStart: () => void;
  onDragOver: (e: React.DragEvent) => void;
  onDrop: () => void;
  onDragEnd: () => void;
}

export const AccountCard: React.FC<AccountCardProps> = ({
  account,
  nowMs,
  selected,
  privacyMask,
  draggableEnabled,
  isDragging,
  isDragOver,
  onSelect,
  onCopy,
  onIncrementHotp,
  onOpenContextMenu,
  onDragStart,
  onDragOver,
  onDrop,
  onDragEnd,
}) => {
  const [hovered, setHovered] = useState(false);
  const title = formatAccountTitle(account.issuer, account.name);
  const countdown = computeCountdown(account, nowMs);
  const masked = privacyMask && !hovered;
  const formattedCode = formatOtpCode(account.code, masked);
  const remainingSeconds = Math.max(1, Math.ceil(countdown.remainingMs / 1_000));

  const handleCardClick = () => {
    onSelect();
    onCopy();
  };

  const handleContextMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    onSelect();
    onOpenContextMenu(e.clientX, e.clientY);
  };

  const handleMenuButtonClick = (e: React.MouseEvent<HTMLButtonElement>) => {
    e.stopPropagation();
    onSelect();
    const rect = e.currentTarget.getBoundingClientRect();
    onOpenContextMenu(Math.max(12, rect.right - 172), rect.bottom + 4);
  };

  const handleHotpRefresh = (e: React.MouseEvent<HTMLButtonElement>) => {
    e.stopPropagation();
    onIncrementHotp();
  };

  return (
    <div
      className={`account-card${selected ? ' selected' : ''}${isDragging ? ' dragging' : ''}${
        isDragOver ? ' drag-over' : ''
      }`}
      role="listitem"
      tabIndex={0}
      draggable={draggableEnabled}
      data-testid={`account-card-${account.id}`}
      onFocus={(e) => {
        if (e.target === e.currentTarget) onSelect();
      }}
      onClick={handleCardClick}
      onContextMenu={handleContextMenu}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing || e.target !== e.currentTarget) {
          return;
        }
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          e.stopPropagation();
          onCopy();
        }
      }}
      onDragStart={(e) => {
        if (!draggableEnabled) {
          e.preventDefault();
          return;
        }
        if (e.dataTransfer) {
          e.dataTransfer.effectAllowed = 'move';
          e.dataTransfer.setData('text/plain', account.id);
        }
        onDragStart();
      }}
      onDragOver={onDragOver}
      onDrop={onDrop}
      onDragEnd={onDragEnd}
    >
      <div className="account-card-header">
        <div className="account-title-wrap">
          {account.pinned && (
            <span className="account-pin-icon" title="已置顶" aria-label="已置顶">
              <PinIcon size={13} />
            </span>
          )}
          <span className="account-title" title={title}>
            {title}
          </span>
        </div>

        <button
          type="button"
          className="icon-btn account-card-menu-btn"
          aria-label={`操作 ${title}`}
          title="账号菜单"
          onClick={handleMenuButtonClick}
        >
          <MoreVertIcon size={17} />
        </button>
      </div>

      <div className="account-card-body">
        <span
          className={`otp-code${countdown.isExpiring ? ' expiring' : ''}${masked ? ' masked' : ''}`}
          data-testid={`otp-code-${account.id}`}
          data-expiring={countdown.isExpiring ? 'true' : 'false'}
        >
          {formattedCode}
        </span>

        {account.otp_type === 'totp' ? (
          <CountdownTimer
            progress={countdown.progress}
            remainingSeconds={remainingSeconds}
            isExpiring={countdown.isExpiring}
          />
        ) : (
          <button
            type="button"
            className="hotp-refresh-btn"
            aria-label={`刷新 ${title} 验证码`}
            title="生成下一个 HOTP 验证码"
            onClick={handleHotpRefresh}
          >
            <RefreshIcon size={19} />
          </button>
        )}
      </div>

      {account.note && (
        <div className="account-note" title={account.note}>
          {account.note}
        </div>
      )}
    </div>
  );
};
