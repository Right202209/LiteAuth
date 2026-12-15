import React, { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from 'react';
import type { AccountOtpView, VaultStatus } from '../types/otp';
import { DEFAULT_SETTINGS } from '../types/otp';
import type { LiteAuthApi } from '../services/api';
import { tauriApi } from '../services/api';
import {
  formatIpcError,
  formatOtpCode,
  sortAccountsForPopup,
} from '../utils/format';
import { useTheme } from '../hooks/useTheme';
import { useOtpClock, computeCountdown } from '../hooks/useOtpClock';
import { useVirtualList } from '../hooks/useVirtualList';
import { CountdownTimer } from './CountdownTimer';
import { LockIcon, PlusIcon, RefreshIcon, SearchIcon } from './Icons';

interface QuickPopupProps {
  api?: LiteAuthApi;
}

const HOTP_COOLDOWN_MS = 1_000;
const COPY_AUTO_HIDE_MS = 320;
const ESTIMATED_QUICK_ROW_HEIGHT = 40;

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

function isVaultLockedError(err: unknown): boolean {
  return Boolean(
    err && typeof err === 'object' && 'code' in err && (err as { code?: unknown }).code === 'VAULT_LOCKED',
  );
}

export const QuickPopup: React.FC<QuickPopupProps> = ({ api = tauriApi }) => {
  const [status, setStatus] = useState<VaultStatus>({
    initialized: false,
    unlocked: false,
    corrupted: false,
    corruption_message: null,
    recovery_notice: null,
    auth_mode: 'dpapi',
    account_count: 0,
    portable_mode: false,
    settings: DEFAULT_SETTINGS,
  });
  // Inside Tauri the quick-popup window starts hidden — pause rendering and clock until explicitly opened.
  const [popupVisible, setPopupVisible] = useState<boolean>(() => !isTauriRuntime());
  const popupVisibleRef = useRef(popupVisible);
  popupVisibleRef.current = popupVisible;

  const [accounts, setAccounts] = useState<AccountOtpView[]>([]);
  const [query, setQuery] = useState('');
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [hotpCoolingIds, setHotpCoolingIds] = useState<Record<string, boolean>>({});
  const [unlockPassword, setUnlockPassword] = useState('');
  const [unlockError, setUnlockError] = useState<string | null>(null);
  const [unlocking, setUnlocking] = useState(false);

  const listRef = useRef<HTMLElement>(null);
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const unlockInputRef = useRef<HTMLInputElement | null>(null);
  const hideTimerRef = useRef<number | null>(null);
  const hotpTimersRef = useRef<Record<string, number>>({});
  const refreshSeqRef = useRef(0);

  useTheme(status.settings.theme);

  const clearPendingHide = useCallback(() => {
    if (hideTimerRef.current !== null) {
      window.clearTimeout(hideTimerRef.current);
      hideTimerRef.current = null;
    }
  }, []);

  const transitionToLocked = useCallback(() => {
    refreshSeqRef.current += 1;
    clearPendingHide();
    setStatus((prev) => ({ ...prev, unlocked: false }));
    setAccounts([]);
    setQuery('');
    setCopiedId(null);
    setUnlockPassword('');
  }, [clearPendingHide]);

  useEffect(() => {
    const timers = hotpTimersRef.current;
    const onBlur = () => {
      setUnlockPassword('');
    };
    window.addEventListener('blur', onBlur);
    return () => {
      window.removeEventListener('blur', onBlur);
      clearPendingHide();
      Object.values(timers).forEach((timerId) => window.clearTimeout(timerId));
    };
  }, [clearPendingHide]);

  const loadState = useCallback(async () => {
    const seq = ++refreshSeqRef.current;
    try {
      const st = await api.getVaultStatus();
      if (seq !== refreshSeqRef.current) {
        return;
      }
      setStatus(st);
      if (st.unlocked && popupVisibleRef.current) {
        const list = await api.listQuickAccounts();
        if (seq === refreshSeqRef.current) {
          setAccounts(list);
        }
      } else if (!st.unlocked) {
        setAccounts([]);
      }
    } catch (err) {
      if (seq === refreshSeqRef.current && isVaultLockedError(err)) {
        transitionToLocked();
      }
    }
  }, [api, transitionToLocked]);

  const refreshAccounts = useCallback(async () => {
    if (!popupVisibleRef.current) {
      return;
    }
    const seq = ++refreshSeqRef.current;
    try {
      const list = await api.listQuickAccounts();
      if (seq === refreshSeqRef.current) {
        setAccounts(list);
      }
    } catch (err) {
      if (seq === refreshSeqRef.current && isVaultLockedError(err)) {
        transitionToLocked();
      }
    }
  }, [api, transitionToLocked]);

  useEffect(() => {
    void loadState();
  }, [loadState]);

  // Listen to backend Tauri events for tray popup opening/hiding and cross-window sync
  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];

    if (isTauriRuntime()) {
      void import('@tauri-apps/api/event').then(({ listen }) => {
        const register = (eventName: string, handler: () => void) => {
          void listen(eventName, handler).then((fn) => {
            if (active) {
              unlisteners.push(fn);
            } else {
              fn();
            }
          });
        };

        register('quick-popup-opened', () => {
          clearPendingHide();
          popupVisibleRef.current = true;
          setPopupVisible(true);
          setCopiedId(null);
          setQuery('');
          setSelectedIndex(0);
          setUnlockPassword('');
          setUnlockError(null);
          void loadState().then(() => {
            window.setTimeout(() => {
              searchInputRef.current?.focus();
              unlockInputRef.current?.focus();
            }, 20);
          });
        });

        register('quick-popup-hidden', () => {
          clearPendingHide();
          popupVisibleRef.current = false;
          setPopupVisible(false);
          setUnlockPassword('');
          // Release large account arrays while hidden so the hidden WebView stays near idle memory
          setAccounts([]);
        });

        register('vault-updated', () => {
          if (popupVisibleRef.current && hideTimerRef.current === null) {
            void loadState();
          }
        });

        register('vault-unlocked', () => {
          setUnlockPassword('');
          setUnlockError(null);
          if (popupVisibleRef.current) {
            void loadState();
          }
        });

        register('vault-locked', () => {
          transitionToLocked();
        });
      });
    }

    return () => {
      active = false;
      unlisteners.forEach((fn) => fn());
    };
  }, [clearPendingHide, loadState, transitionToLocked]);

  const nowMs = useOtpClock(accounts, popupVisible && status.unlocked, refreshAccounts);

  const sortedAccounts = useMemo(
    () => sortAccountsForPopup(accounts, status.settings.popup_sort_recent),
    [accounts, status.settings.popup_sort_recent],
  );
  const searchIndex = useMemo(
    () => sortedAccounts.map((acc) => `${acc.issuer} ${acc.name} ${acc.note}`.toLowerCase()),
    [sortedAccounts],
  );
  const deferredQuery = useDeferredValue(query);
  const effectiveQuery = sortedAccounts.length > 200 ? deferredQuery : query;

  const visibleAccounts = useMemo(() => {
    const normalized = effectiveQuery.trim().toLowerCase();
    if (!normalized) {
      return sortedAccounts;
    }
    const matched: AccountOtpView[] = [];
    for (let i = 0; i < sortedAccounts.length; i += 1) {
      if (searchIndex[i].includes(normalized)) {
        matched.push(sortedAccounts[i]);
      }
    }
    return matched;
  }, [sortedAccounts, searchIndex, effectiveQuery]);

  const virtualList = useVirtualList({
    itemCount: popupVisible ? visibleAccounts.length : 0,
    estimatedItemHeight: ESTIMATED_QUICK_ROW_HEIGHT,
    containerRef: listRef,
    active: popupVisible && status.unlocked && !status.corrupted,
    fallbackViewportHeight: 320,
  });

  const renderedAccounts = useMemo(
    () =>
      popupVisible
        ? visibleAccounts.slice(virtualList.startIndex, virtualList.endIndex)
        : [],
    [popupVisible, visibleAccounts, virtualList.startIndex, virtualList.endIndex],
  );

  useEffect(() => {
    setSelectedIndex((prev) => {
      if (visibleAccounts.length === 0) {
        return 0;
      }
      return Math.min(prev, visibleAccounts.length - 1);
    });
  }, [visibleAccounts.length]);

  const handleCopyRow = useCallback(
    async (id: string) => {
      try {
        await api.copyAccountOtp(id);
        setCopiedId(id);
        clearPendingHide();
        hideTimerRef.current = window.setTimeout(() => {
          hideTimerRef.current = null;
          setCopiedId(null);
          void api.hideQuickPopup().catch(() => undefined);
        }, COPY_AUTO_HIDE_MS);
      } catch (err) {
        if (isVaultLockedError(err)) {
          transitionToLocked();
        }
      }
    },
    [api, clearPendingHide, transitionToLocked],
  );

  const handleHotpRefresh = useCallback(
    async (e: React.MouseEvent<HTMLButtonElement>, id: string) => {
      e.stopPropagation();
      // Synchronous ref gate prevents double-increment on rapid clicks before React re-renders
      if (hotpTimersRef.current[id] !== undefined) {
        return;
      }
      const timerId = window.setTimeout(() => {
        delete hotpTimersRef.current[id];
        setHotpCoolingIds((prev) => ({ ...prev, [id]: false }));
      }, HOTP_COOLDOWN_MS);
      hotpTimersRef.current[id] = timerId;
      setHotpCoolingIds((prev) => ({ ...prev, [id]: true }));

      try {
        const updated = await api.incrementHotp(id);
        setAccounts((prev) => prev.map((a) => (a.id === id ? updated : a)));
      } catch (err) {
        if (isVaultLockedError(err)) {
          transitionToLocked();
        }
      }
    },
    [api, transitionToLocked],
  );

  const handleUnlockSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!unlockPassword) {
      setUnlockError('请输入主密码');
      return;
    }
    setUnlocking(true);
    setUnlockError(null);
    try {
      const st = await api.unlockVault(unlockPassword);
      setStatus(st);
      setUnlockPassword('');
      const list = await api.listQuickAccounts();
      setAccounts(list);
      window.setTimeout(() => searchInputRef.current?.focus(), 20);
    } catch (err) {
      setUnlockError(formatIpcError(err));
    } finally {
      setUnlocking(false);
    }
  };

  const handleLock = async () => {
    try {
      const st = await api.lockVault();
      transitionToLocked();
      setStatus(st);
    } catch {
      // Ignore
    }
  };

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.nativeEvent.isComposing || e.defaultPrevented) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      if (query) {
        setQuery('');
      } else {
        void api.hideQuickPopup().catch(() => undefined);
      }
      return;
    }

    if (!status.unlocked || visibleAccounts.length === 0) {
      return;
    }

    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const delta = e.key === 'ArrowDown' ? 1 : -1;
      const next = (selectedIndex + delta + visibleAccounts.length) % visibleAccounts.length;
      setSelectedIndex(next);
      virtualList.scrollToIndex(next);
      const nextAcc = visibleAccounts[next];
      const row = listRef.current?.querySelector<HTMLElement>(
        `[data-testid="quick-row-${CSS.escape ? CSS.escape(nextAcc.id) : nextAcc.id}"]`,
      );
      row?.scrollIntoView?.({ block: 'nearest' });
    } else if (e.key === 'Enter') {
      // Never hijack Enter when the user explicitly focused an action button (footer / HOTP / lock)
      const targetEl = e.target as HTMLElement | null;
      if (targetEl?.closest('button')) {
        return;
      }
      e.preventDefault();
      const target = visibleAccounts[selectedIndex];
      if (target) {
        void handleCopyRow(target.id);
      }
    }
  };

  return (
    <div className="quick-popup-shell" onKeyDown={handleKeyDown}>
      {status.corrupted ? (
        <div className="quick-popup-empty">
          <p>本地密钥库数据损坏，请打开主窗口执行恢复。</p>
          <button
            type="button"
            className="btn btn-primary"
            onClick={() => void api.openMainWindow(null)}
          >
            打开恢复界面
          </button>
        </div>
      ) : !status.unlocked ? (
        <form className="quick-popup-lock" onSubmit={handleUnlockSubmit}>
          <div className="quick-popup-lock-head">
            <LockIcon size={18} />
            <span>LiteAuth 已锁定</span>
          </div>
          {unlockError && (
            <div className="error-banner" role="alert">
              {unlockError}
            </div>
          )}
          <div className="field">
            <input
              ref={unlockInputRef}
              type="password"
              autoFocus
              aria-label="主密码"
              placeholder="输入主密码以解锁…"
              value={unlockPassword}
              onChange={(e) => setUnlockPassword(e.target.value)}
            />
          </div>
          <button type="submit" className="btn btn-primary" disabled={unlocking}>
            {unlocking ? '解锁中…' : '解锁'}
          </button>
        </form>
      ) : (
        <>
          <header className="quick-popup-header">
            <div className="quick-popup-search">
              <SearchIcon size={15} />
              <input
                ref={searchInputRef}
                type="text"
                autoFocus
                aria-label="搜索软件名或账号"
                placeholder="搜索软件名或账号..."
                value={query}
                onChange={(e) => {
                  setQuery(e.target.value);
                  setSelectedIndex(0);
                }}
              />
            </div>
            {status.auth_mode === 'master_password' && (
              <button
                type="button"
                className="icon-btn quick-popup-lock-btn"
                aria-label="立即锁定"
                title="立即锁定"
                onClick={() => void handleLock()}
              >
                <LockIcon size={16} />
              </button>
            )}
          </header>

          <main ref={listRef} className="quick-popup-list" role="listbox" aria-label="快捷验证码列表">
            {accounts.length === 0 ? (
              <div className="quick-popup-empty">
                <p>暂无账号</p>
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={() => void api.openMainWindow('add')}
                >
                  <PlusIcon size={15} />
                  添加账号
                </button>
              </div>
            ) : visibleAccounts.length === 0 ? (
              <div className="quick-popup-empty">
                <p>没有找到与“{query.trim()}”匹配的账号</p>
              </div>
            ) : (
              <>
                {virtualList.topSpacerHeight > 0 && (
                  <div
                    aria-hidden="true"
                    style={{ height: virtualList.topSpacerHeight, flexShrink: 0 }}
                  />
                )}
                {renderedAccounts.map((acc, sliceIdx) => {
                  const idx = virtualList.startIndex + sliceIdx;
                  const countdown = computeCountdown(acc, nowMs);
                  const remainingSeconds = Math.max(1, Math.ceil(countdown.remainingMs / 1_000));
                  const isSelected = idx === selectedIndex;
                  const isCopied = copiedId === acc.id;
                  const displayCode = formatOtpCode(acc.code, status.settings.privacy_mask);
                  const primaryLabel = acc.issuer.trim() || acc.name.trim() || '未命名账号';
                  const secondaryLabel =
                    acc.issuer.trim() && acc.name.trim() ? acc.name.trim() : '';

                  return (
                    <div
                      key={acc.id}
                      role="option"
                      aria-selected={isSelected}
                      data-testid={`quick-row-${acc.id}`}
                      className={`quick-row${isSelected ? ' selected' : ''}${isCopied ? ' copied' : ''}`}
                      onMouseMove={() => setSelectedIndex(idx)}
                      onClick={() => void handleCopyRow(acc.id)}
                    >
                      <div className="quick-row-meta">
                        <span className="quick-row-issuer" title={primaryLabel}>
                          {primaryLabel}
                        </span>
                        {secondaryLabel && (
                          <span className="quick-row-account" title={secondaryLabel}>
                            · {secondaryLabel}
                          </span>
                        )}
                      </div>

                      <div className="quick-row-right">
                        {isCopied ? (
                          <span className="quick-row-copied-badge" role="status">
                            已复制
                          </span>
                        ) : (
                          <span
                            className={`quick-row-code${countdown.isExpiring ? ' expiring' : ''}${
                              status.settings.privacy_mask ? ' masked' : ''
                            }`}
                            data-testid={`quick-code-${acc.id}`}
                          >
                            {displayCode}
                          </span>
                        )}

                        {acc.otp_type === 'totp' ? (
                          <CountdownTimer
                            progress={countdown.progress}
                            remainingSeconds={remainingSeconds}
                            isExpiring={countdown.isExpiring}
                            size={18}
                          />
                        ) : (
                          <button
                            type="button"
                            className="quick-hotp-btn"
                            aria-label={`刷新 ${primaryLabel} 验证码`}
                            title="刷新 HOTP（不收起浮窗）"
                            disabled={Boolean(hotpCoolingIds[acc.id])}
                            onClick={(e) => void handleHotpRefresh(e, acc.id)}
                          >
                            <RefreshIcon size={14} />
                          </button>
                        )}
                      </div>
                    </div>
                  );
                })}
                {virtualList.bottomSpacerHeight > 0 && (
                  <div
                    aria-hidden="true"
                    style={{ height: virtualList.bottomSpacerHeight, flexShrink: 0 }}
                  />
                )}
              </>
            )}
          </main>
        </>
      )}

      <footer className="quick-popup-footer">
        <button
          type="button"
          className="quick-footer-btn"
          onClick={() => void api.openMainWindow(null)}
        >
          打开主窗口
        </button>
        {status.unlocked && (
          <>
            <button
              type="button"
              className="quick-footer-btn"
              onClick={() => void api.openMainWindow('add')}
            >
              + 添加
            </button>
            <button
              type="button"
              className="quick-footer-btn"
              onClick={() => void api.openMainWindow('settings')}
            >
              设置
            </button>
          </>
        )}
        <button
          type="button"
          className="quick-footer-btn danger"
          onClick={() => void api.quitApp()}
        >
          退出
        </button>
      </footer>
    </div>
  );
};
