import React from 'react';
import { ShieldKeyIcon } from './Icons';

interface EmptyStateProps {
  hasSearchQuery: boolean;
  onAddClick: () => void;
}

export const EmptyState: React.FC<EmptyStateProps> = ({ hasSearchQuery, onAddClick }) => {
  if (hasSearchQuery) {
    return (
      <div className="empty-state">
        <h2>未找到匹配的账号</h2>
        <p>尝试使用其他关键词搜索发行方、账号名或备注。</p>
      </div>
    );
  }

  return (
    <div className="empty-state">
      <div className="empty-state-icon">
        <ShieldKeyIcon size={34} />
      </div>
      <h2>尚未添加 2FA 账号</h2>
      <p>点击右下角「+」按钮，通过手动输入密钥、粘贴链接或扫码添加首个双重验证码。</p>
      <button
        type="button"
        className="btn btn-primary"
        style={{ marginTop: 18 }}
        onClick={onAddClick}
      >
        添加首个账号
      </button>
    </div>
  );
};
