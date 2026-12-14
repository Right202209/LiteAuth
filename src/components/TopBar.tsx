import React, { useEffect, useRef, useState } from 'react';
import {
  CloseIcon,
  LockIcon,
  MoreVertIcon,
  PinIcon,
  SearchIcon,
  SettingsIcon,
  ShieldKeyIcon,
} from './Icons';

interface TopBarProps {
  searchQuery: string;
  searchOpen: boolean;
  alwaysOnTop: boolean;
  canLock: boolean;
  onSearchOpenChange: (open: boolean) => void;
  onSearchChange: (value: string) => void;
  onToggleAlwaysOnTop: () => void;
  onOpenSettings: () => void;
  onLock: () => void;
}

export const TopBar: React.FC<TopBarProps> = ({
  searchQuery,
  searchOpen,
  alwaysOnTop,
  canLock,
  onSearchOpenChange,
  onSearchChange,
  onToggleAlwaysOnTop,
  onOpenSettings,
  onLock,
}) => {
  const [menuOpen, setMenuOpen] = useState(false);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (searchOpen) {
      searchInputRef.current?.focus();
    }
  }, [searchOpen]);

  useEffect(() => {
    if (!menuOpen) {
      return;
    }
    const handlePointerDown = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        setMenuOpen(false);
      }
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopImmediatePropagation();
        setMenuOpen(false);
      }
    };
    window.addEventListener('mousedown', handlePointerDown);
    window.addEventListener('keydown', handleKeyDown, true);
    return () => {
      window.removeEventListener('mousedown', handlePointerDown);
      window.removeEventListener('keydown', handleKeyDown, true);
    };
  }, [menuOpen]);

  return (
    <header className="top-bar">
      {searchOpen ? (
        <div className="search-pill">
          <SearchIcon size={17} />
          <input
            ref={searchInputRef}
            type="text"
            value={searchQuery}
            onChange={(e) => onSearchChange(e.target.value)}
            placeholder="搜索发行方、账号名或备注…"
            aria-label="搜索账号"
          />
          <button
            type="button"
            className="icon-btn"
            style={{ width: 28, height: 28 }}
            aria-label="关闭搜索"
            onClick={() => {
              onSearchChange('');
              onSearchOpenChange(false);
            }}
          >
            <CloseIcon size={16} />
          </button>
        </div>
      ) : (
        <div className="top-bar-brand">
          <ShieldKeyIcon size={24} className="top-bar-logo" />
          <h1 className="top-bar-title">LiteAuth</h1>
        </div>
      )}

      <div className="top-bar-actions">
        <button
          type="button"
          className={`icon-btn${alwaysOnTop ? ' active' : ''}`}
          aria-label="窗口置顶"
          aria-pressed={alwaysOnTop}
          title={alwaysOnTop ? '取消窗口置顶' : '窗口置顶'}
          onClick={onToggleAlwaysOnTop}
        >
          <PinIcon size={17} />
        </button>

        {!searchOpen && (
          <button
            type="button"
            className="icon-btn"
            aria-label="搜索"
            title="搜索 (Ctrl+F)"
            onClick={() => onSearchOpenChange(true)}
          >
            <SearchIcon size={19} />
          </button>
        )}

        <div ref={menuRef} style={{ position: 'relative' }}>
          <button
            type="button"
            className="icon-btn"
            aria-label="更多菜单"
            aria-expanded={menuOpen}
            title="更多选项"
            onClick={() => setMenuOpen((prev) => !prev)}
          >
            <MoreVertIcon size={19} />
          </button>

          {menuOpen && (
            <div
              className="dropdown-menu"
              style={{ position: 'absolute', right: 0, top: 40 }}
              role="menu"
            >
              <button
                type="button"
                className="dropdown-item"
                role="menuitem"
                onClick={() => {
                  setMenuOpen(false);
                  onOpenSettings();
                }}
              >
                <SettingsIcon size={16} />
                <span>设置与备份</span>
              </button>
              {canLock && (
                <button
                  type="button"
                  className="dropdown-item"
                  role="menuitem"
                  onClick={() => {
                    setMenuOpen(false);
                    onLock();
                  }}
                >
                  <LockIcon size={16} />
                  <span>立即锁定 (Ctrl+L)</span>
                </button>
              )}
            </div>
          )}
        </div>
      </div>
    </header>
  );
};
