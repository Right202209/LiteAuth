import React, { useEffect, useRef, useState } from 'react';
import {
  CheckIcon,
  ChevronDownIcon,
  CloseIcon,
  CodeIcon,
  LockIcon,
  MoreVertIcon,
  PinIcon,
  SearchIcon,
  SettingsIcon,
  ShieldKeyIcon,
} from './Icons';

export type AppView = 'authenticator' | 'base64';

interface TopBarProps {
  activeView: AppView;
  searchInputRef: React.RefObject<HTMLInputElement | null>;
  searchQuery: string;
  searchOpen: boolean;
  modalOpen: boolean;
  alwaysOnTop: boolean;
  canLock: boolean;
  onViewChange: (view: AppView) => void;
  onSearchOpenChange: (open: boolean) => void;
  onSearchChange: (value: string) => void;
  onToggleAlwaysOnTop: () => void;
  onOpenSettings: () => void;
  onLock: () => void;
}

const VIEW_OPTIONS: ReadonlyArray<{
  view: AppView;
  title: string;
  subtitle: string;
}> = [
  { view: 'authenticator', title: 'LiteAuth', subtitle: '2FA 验证码列表' },
  { view: 'base64', title: 'Base64 解码', subtitle: 'Base64 / URL-Safe 实时解码' },
];

function handleMenuListKeyDown(
  e: React.KeyboardEvent<HTMLDivElement>,
  menuEl: HTMLDivElement | null,
) {
  if (!menuEl) {
    return;
  }
  const items = Array.from(
    menuEl.querySelectorAll<HTMLButtonElement>('[role="menuitem"], [role="menuitemradio"]'),
  );
  if (items.length === 0) {
    return;
  }
  const currentIdx = items.indexOf(document.activeElement as HTMLButtonElement);
  if (e.key === 'ArrowDown') {
    e.preventDefault();
    items[(currentIdx + 1) % items.length]?.focus();
  } else if (e.key === 'ArrowUp') {
    e.preventDefault();
    items[(currentIdx - 1 + items.length) % items.length]?.focus();
  } else if (e.key === 'Home') {
    e.preventDefault();
    items[0]?.focus();
  } else if (e.key === 'End') {
    e.preventDefault();
    items[items.length - 1]?.focus();
  }
}

export const TopBar: React.FC<TopBarProps> = ({
  activeView,
  searchInputRef,
  searchQuery,
  searchOpen,
  modalOpen,
  alwaysOnTop,
  canLock,
  onViewChange,
  onSearchOpenChange,
  onSearchChange,
  onToggleAlwaysOnTop,
  onOpenSettings,
  onLock,
}) => {
  const [menuOpen, setMenuOpen] = useState(false);
  const [switcherOpen, setSwitcherOpen] = useState(false);

  const menuRef = useRef<HTMLDivElement>(null);
  const menuListRef = useRef<HTMLDivElement>(null);
  const menuTriggerRef = useRef<HTMLButtonElement>(null);

  const switcherRef = useRef<HTMLDivElement>(null);
  const switcherListRef = useRef<HTMLDivElement>(null);
  const switcherTriggerRef = useRef<HTMLButtonElement>(null);

  const showSearchBar = activeView === 'authenticator' && searchOpen;
  const currentTitle = activeView === 'base64' ? 'Base64 解码' : 'LiteAuth';

  useEffect(() => {
    if (showSearchBar) {
      setSwitcherOpen(false);
      setMenuOpen(false);
      searchInputRef.current?.focus();
    }
  }, [showSearchBar, searchInputRef]);

  useEffect(() => {
    if (modalOpen) {
      setSwitcherOpen(false);
      setMenuOpen(false);
    }
  }, [modalOpen]);

  useEffect(() => {
    setSwitcherOpen(false);
    setMenuOpen(false);
  }, [activeView]);

  useEffect(() => {
    if (!menuOpen && !switcherOpen) {
      return;
    }
    const handlePointerDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (menuOpen && menuRef.current && !menuRef.current.contains(target)) {
        setMenuOpen(false);
      }
      if (switcherOpen && switcherRef.current && !switcherRef.current.contains(target)) {
        setSwitcherOpen(false);
      }
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (!e.isComposing && e.key === 'Escape') {
        e.preventDefault();
        e.stopImmediatePropagation();
        if (switcherOpen) {
          setSwitcherOpen(false);
          switcherTriggerRef.current?.focus();
        }
        if (menuOpen) {
          setMenuOpen(false);
          menuTriggerRef.current?.focus();
        }
      }
    };
    window.addEventListener('mousedown', handlePointerDown);
    window.addEventListener('keydown', handleKeyDown, true);
    return () => {
      window.removeEventListener('mousedown', handlePointerDown);
      window.removeEventListener('keydown', handleKeyDown, true);
    };
  }, [menuOpen, switcherOpen]);

  useEffect(() => {
    if (switcherOpen) {
      const activeItem = switcherListRef.current?.querySelector<HTMLButtonElement>(
        '[aria-checked="true"]',
      );
      activeItem?.focus();
    }
  }, [switcherOpen]);

  useEffect(() => {
    if (menuOpen) {
      menuListRef.current?.querySelector<HTMLButtonElement>('[role="menuitem"]')?.focus();
    }
  }, [menuOpen]);

  return (
    <header className="top-bar">
      {showSearchBar ? (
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
        <div ref={switcherRef} className="top-bar-switcher-wrap">
          <h1 className="top-bar-heading">
            <button
              ref={switcherTriggerRef}
              type="button"
              className={`top-bar-switcher${switcherOpen ? ' open' : ''}`}
              aria-haspopup="menu"
              aria-expanded={switcherOpen}
              aria-label={`当前视图：${currentTitle}，点击切换功能视图`}
              title="切换功能视图"
              onClick={() => {
                setMenuOpen(false);
                setSwitcherOpen((prev) => !prev);
              }}
            >
              {activeView === 'base64' ? (
                <CodeIcon size={24} className="top-bar-logo" />
              ) : (
                <ShieldKeyIcon size={24} className="top-bar-logo" />
              )}
              <span className="top-bar-title">{currentTitle}</span>
              <ChevronDownIcon
                size={16}
                className={`top-bar-switcher-chevron${switcherOpen ? ' open' : ''}`}
              />
            </button>
          </h1>

          {switcherOpen && (
            <div
              ref={switcherListRef}
              className="dropdown-menu top-bar-switcher-menu"
              role="menu"
              aria-label="视图切换菜单"
              onKeyDown={(e) => handleMenuListKeyDown(e, switcherListRef.current)}
            >
              {VIEW_OPTIONS.map((opt) => {
                const selected = activeView === opt.view;
                return (
                  <button
                    key={opt.view}
                    type="button"
                    className={`dropdown-item top-bar-switcher-item${selected ? ' active' : ''}`}
                    role="menuitemradio"
                    aria-checked={selected}
                    onClick={() => {
                      setSwitcherOpen(false);
                      onViewChange(opt.view);
                    }}
                  >
                    <span className="top-bar-switcher-item-icon">
                      {opt.view === 'base64' ? (
                        <CodeIcon size={18} />
                      ) : (
                        <ShieldKeyIcon size={18} />
                      )}
                    </span>
                    <span className="top-bar-switcher-item-text">
                      <span className="top-bar-switcher-item-title">{opt.title}</span>
                      <span className="top-bar-switcher-item-sub">{opt.subtitle}</span>
                    </span>
                    {selected && <CheckIcon size={16} className="top-bar-switcher-check" />}
                  </button>
                );
              })}
            </div>
          )}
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

        {activeView === 'authenticator' && !searchOpen && (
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
            ref={menuTriggerRef}
            type="button"
            className="icon-btn"
            aria-haspopup="menu"
            aria-label="更多菜单"
            aria-expanded={menuOpen}
            title="更多选项"
            onClick={() => {
              setSwitcherOpen(false);
              setMenuOpen((prev) => !prev);
            }}
          >
            <MoreVertIcon size={19} />
          </button>

          {menuOpen && (
            <div
              ref={menuListRef}
              className="dropdown-menu"
              style={{ position: 'absolute', right: 0, top: 40 }}
              role="menu"
              onKeyDown={(e) => handleMenuListKeyDown(e, menuListRef.current)}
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
