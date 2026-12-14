import React, { useEffect, useRef, useState } from 'react';
import { CropIcon, ImportIcon, KeyIcon, LinkIcon, PlusIcon, QrIcon } from './Icons';

export type AddMode = 'manual' | 'uri' | 'qr' | 'batch';

interface FabMenuProps {
  onSelectMode: (mode: AddMode) => void;
  onStartScreenSnip: () => void;
}

export const FabMenu: React.FC<FabMenuProps> = ({ onSelectMode, onStartScreenSnip }) => {
  const [open, setOpen] = useState(false);
  const containerRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) {
      return;
    }
    const handlePointerDown = (e: MouseEvent) => {
      if (containerRef.current && !containerRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopImmediatePropagation();
        setOpen(false);
      }
    };
    window.addEventListener('mousedown', handlePointerDown);
    window.addEventListener('keydown', handleKeyDown, true);
    return () => {
      window.removeEventListener('mousedown', handlePointerDown);
      window.removeEventListener('keydown', handleKeyDown, true);
    };
  }, [open]);

  const choose = (mode: AddMode) => {
    setOpen(false);
    onSelectMode(mode);
  };

  return (
    <div ref={containerRef} className="fab-container">
      {open && (
        <div className="fab-menu" role="menu" aria-label="添加方式">
          <button
            type="button"
            className="fab-menu-item"
            role="menuitem"
            onClick={() => choose('manual')}
          >
            <KeyIcon size={17} />
            <span>手动输入密钥</span>
          </button>
          <button
            type="button"
            className="fab-menu-item"
            role="menuitem"
            onClick={() => choose('uri')}
          >
            <LinkIcon size={17} />
            <span>粘贴 otpauth:// 链接</span>
          </button>
          <button
            type="button"
            className="fab-menu-item"
            role="menuitem"
            onClick={() => choose('qr')}
          >
            <QrIcon size={17} />
            <span>图片 / 剪贴板扫码</span>
          </button>
          <button
            type="button"
            className="fab-menu-item"
            role="menuitem"
            onClick={() => {
              setOpen(false);
              onStartScreenSnip();
            }}
          >
            <CropIcon size={17} />
            <span>屏幕截屏扫码</span>
          </button>
          <button
            type="button"
            className="fab-menu-item"
            role="menuitem"
            onClick={() => choose('batch')}
          >
            <ImportIcon size={17} />
            <span>批量迁移 / 备份导入</span>
          </button>
        </div>
      )}

      <button
        type="button"
        className={`fab-button${open ? ' open' : ''}`}
        aria-label="添加账号"
        aria-expanded={open}
        title="添加账号 (Ctrl+N)"
        onClick={() => setOpen((prev) => !prev)}
      >
        <PlusIcon size={26} />
      </button>
    </div>
  );
};
