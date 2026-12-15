import React, { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from 'react';
import type {
  AccountOtpView,
  AddAccountInput,
  BatchImportResult,
  ParsedAccountPreview,
  ScreenCapturePreview,
  ScreenRegion,
  UpdateAccountInput,
  VaultSettings,
  VaultStatus,
} from './types/otp';
import { DEFAULT_SETTINGS } from './types/otp';
import type { LiteAuthApi } from './services/api';
import { tauriApi } from './services/api';
import { formatIpcError } from './utils/format';
import { useTheme } from './hooks/useTheme';
import { useOtpClock } from './hooks/useOtpClock';
import { useAutoLock } from './hooks/useAutoLock';
import { useVirtualList } from './hooks/useVirtualList';
import { TopBar, type AppView } from './components/TopBar';
import {
  Base64DecoderView,
  INITIAL_BASE64_SESSION_STATE,
  type Base64SessionState,
} from './components/Base64DecoderView';
import { AccountCard } from './components/AccountCard';
import { EmptyState } from './components/EmptyState';
import { FabMenu, type AddMode } from './components/FabMenu';
import { AddAccountModal } from './components/AddAccountModal';
import { EditAccountModal } from './components/EditAccountModal';
import { ConfirmDeleteDialog } from './components/ConfirmDeleteDialog';
import { LockScreen } from './components/LockScreen';
import { VaultRecoveryView } from './components/VaultRecoveryView';
import { SettingsModal } from './components/SettingsModal';
import { ScreenSnipOverlay } from './components/ScreenSnipOverlay';
import { SnackBar } from './components/SnackBar';

interface AppProps {
  api?: LiteAuthApi;
}

interface ContextMenuState {
  account: AccountOtpView;
  x: number;
  y: number;
}

const ESTIMATED_CARD_HEIGHT = 96;

export const App: React.FC<AppProps> = ({ api = tauriApi }) => {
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
  const [loading, setLoading] = useState(true);
  const [windowVisible, setWindowVisible] = useState(true);
  const [accounts, setAccounts] = useState<AccountOtpView[]>([]);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLElement>(null);
  const [activeView, setActiveView] = useState<AppView>('authenticator');
  const [base64Session, setBase64Session] = useState<Base64SessionState>(
    INITIAL_BASE64_SESSION_STATE,
  );
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState('');
  const [selectedId, setSelectedId] = useState<string | null>(null);

  const [addModal, setAddModal] = useState<{
    mode: AddMode;
    previews?: ParsedAccountPreview[];
  } | null>(null);
  const [editModal, setEditModal] = useState<{
    account: AccountOtpView;
    revealOpen: boolean;
  } | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<AccountOtpView | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [contextMenu, setContextMenu] = useState<ContextMenuState | null>(null);
  const [snipPreview, setSnipPreview] = useState<ScreenCapturePreview | null>(null);

  const [dragId, setDragId] = useState<string | null>(null);
  const [dragOverId, setDragOverId] = useState<string | null>(null);

  const [toast, setToast] = useState<string | null>(null);
  const toastTimerRef = useRef<number | null>(null);
  const refreshSeqRef = useRef(0);
  const unlockedRef = useRef(false);
  unlockedRef.current = status.unlocked;

  const isVaultLockedError = (err: unknown): boolean =>
    Boolean(
      err && typeof err === 'object' && 'code' in err && (err as { code?: unknown }).code === 'VAULT_LOCKED',
    );

  const showToast = useCallback((message: string) => {
    setToast(message);
    if (toastTimerRef.current !== null) {
      window.clearTimeout(toastTimerRef.current);
    }
    toastTimerRef.current = window.setTimeout(() => {
      setToast(null);
      toastTimerRef.current = null;
    }, 2_600);
  }, []);

  useEffect(() => {
    return () => {
      if (toastTimerRef.current !== null) {
        window.clearTimeout(toastTimerRef.current);
      }
    };
  }, []);

  const resetUiOnLock = useCallback(() => {
    refreshSeqRef.current += 1;
    setAccounts([]);
    setActiveView('authenticator');
    setBase64Session(INITIAL_BASE64_SESSION_STATE);
    setEditModal(null);
    setAddModal(null);
    setDeleteTarget(null);
    setSettingsOpen(false);
    setContextMenu(null);
    setSnipPreview(null);
    setSearchQuery('');
    setSearchOpen(false);
    setSelectedId(null);
  }, []);

  const refreshAccounts = useCallback(async () => {
    const seq = ++refreshSeqRef.current;
    try {
      const list = await api.listAccounts();
      if (seq === refreshSeqRef.current) {
        setAccounts(list);
      }
    } catch (err) {
      if (seq === refreshSeqRef.current) {
        if (isVaultLockedError(err)) {
          setStatus((prev) => ({ ...prev, unlocked: false }));
          resetUiOnLock();
        } else {
          showToast(formatIpcError(err));
        }
      }
    }
  }, [api, resetUiOnLock, showToast]);

  const handleViewChange = useCallback(
    (view: AppView) => {
      setActiveView(view);
      if (view !== 'authenticator') {
        setSearchOpen(false);
        setSearchQuery('');
        setContextMenu(null);
        setSelectedId(null);
      } else {
        void refreshAccounts();
      }
    },
    [refreshAccounts],
  );

  const syncVaultState = useCallback(async () => {
    const seq = ++refreshSeqRef.current;
    try {
      const st = await api.getVaultStatus();
      if (seq !== refreshSeqRef.current) {
        return;
      }
      setStatus(st);
      if (st.unlocked) {
        const list = await api.listAccounts();
        if (seq === refreshSeqRef.current) {
          setAccounts(list);
        }
      } else {
        resetUiOnLock();
      }
    } catch (err) {
      if (seq === refreshSeqRef.current) {
        if (isVaultLockedError(err)) {
          setStatus((prev) => ({ ...prev, unlocked: false }));
          resetUiOnLock();
        } else {
          showToast(formatIpcError(err));
        }
      }
    }
  }, [api, resetUiOnLock, showToast]);

  const loadInitialState = useCallback(async () => {
    setLoading(true);
    try {
      await syncVaultState();
    } finally {
      setLoading(false);
    }
  }, [syncVaultState]);

  useEffect(() => {
    void loadInitialState();
  }, [loadInitialState]);

  const handleLock = useCallback(async () => {
    try {
      const st = await api.lockVault();
      setStatus(st);
      resetUiOnLock();
      showToast('已锁定密钥库');
    } catch (err) {
      showToast(formatIpcError(err));
    }
  }, [api, resetUiOnLock, showToast]);

  // Listen to backend tray/auto-lock/visibility/cross-window sync events inside Tauri (StrictMode-safe)
  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];
    if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
      // Query initial visibility so `--silent` startup starts with the clock paused
      void import('@tauri-apps/api/window')
        .then(({ getCurrentWindow }) => getCurrentWindow().isVisible())
        .then((visible) => {
          if (active) {
            setWindowVisible(visible);
          }
        })
        .catch(() => undefined);

      void import('@tauri-apps/api/event').then(({ listen }) => {
        const register = <T,>(eventName: string, handler: (payload: T) => void) => {
          void listen<T>(eventName, (ev) => handler(ev.payload)).then((fn) => {
            if (active) {
              unlisteners.push(fn);
            } else {
              fn();
            }
          });
        };

        register<void>('vault-locked', () => {
          setStatus((prev) => ({ ...prev, unlocked: false }));
          resetUiOnLock();
        });

        register<void>('vault-unlocked', () => {
          void syncVaultState();
        });

        register<void>('vault-updated', () => {
          void syncVaultState();
        });

        register<void>('main-window-hidden', () => {
          setWindowVisible(false);
        });

        register<void>('main-window-shown', () => {
          setWindowVisible(true);
          if (unlockedRef.current) {
            void refreshAccounts();
          }
        });

        register<string>('main-window-action', (action) => {
          if (!unlockedRef.current) {
            return;
          }
          if (action === 'add') {
            setActiveView('authenticator');
            setSettingsOpen(false);
            setAddModal({ mode: 'manual' });
          } else if (action === 'settings') {
            setAddModal(null);
            setSettingsOpen(true);
          }
        });
      });
    }
    return () => {
      active = false;
      unlisteners.forEach((fn) => fn());
    };
  }, [syncVaultState, resetUiOnLock, refreshAccounts]);

  useTheme(status.settings.theme);

  const nowMs = useOtpClock(
    accounts,
    windowVisible && status.unlocked && activeView === 'authenticator',
    refreshAccounts,
  );

  const anyModalOpen =
    Boolean(addModal) ||
    Boolean(editModal) ||
    Boolean(deleteTarget) ||
    settingsOpen ||
    Boolean(snipPreview);

  useAutoLock(
    status.unlocked && status.auth_mode === 'master_password',
    status.settings.auto_lock_minutes,
    () => {
      void handleLock();
    },
  );

  // Precompute lowercase search index once per accounts change so filtering 10,000 accounts stays fast
  const searchIndex = useMemo(
    () => accounts.map((acc) => `${acc.issuer} ${acc.name} ${acc.note}`.toLowerCase()),
    [accounts],
  );
  const deferredQuery = useDeferredValue(searchQuery);
  const effectiveQuery = accounts.length > 200 ? deferredQuery : searchQuery;

  const visibleAccounts = useMemo(() => {
    const normalized = effectiveQuery.trim().toLowerCase();
    if (!normalized) {
      return accounts;
    }
    const matched: AccountOtpView[] = [];
    for (let i = 0; i < accounts.length; i += 1) {
      if (searchIndex[i].includes(normalized)) {
        matched.push(accounts[i]);
      }
    }
    return matched;
  }, [accounts, searchIndex, effectiveQuery]);

  const virtualList = useVirtualList({
    itemCount: visibleAccounts.length,
    estimatedItemHeight: ESTIMATED_CARD_HEIGHT,
    containerRef: listRef,
    active: activeView === 'authenticator' && status.unlocked && !status.corrupted,
  });

  const renderedAccounts = useMemo(
    () => visibleAccounts.slice(virtualList.startIndex, virtualList.endIndex),
    [visibleAccounts, virtualList.startIndex, virtualList.endIndex],
  );

  const activeId = visibleAccounts.some((account) => account.id === selectedId)
    ? selectedId
    : searchQuery.trim()
      ? visibleAccounts[0]?.id ?? null
      : null;

  const handleCopyAccount = useCallback(
    async (id: string) => {
      try {
        const res = await api.copyAccountOtp(id);
        // Security invariant (AGENTS.md): NEVER print OTP digits in Toast
        if (res.clear_after_seconds > 0) {
          showToast(`已复制验证码（${res.clear_after_seconds}秒后自动清空剪贴板）`);
        } else {
          showToast('已复制验证码');
        }
      } catch (err) {
        showToast(formatIpcError(err));
      }
    },
    [api, showToast],
  );

  const handleClipboardQrShortcut = useCallback(async () => {
    try {
      const items = await api.decodeQrFromClipboard();
      if (items.length === 1) {
        setAddModal({ mode: 'manual', previews: items });
      } else if (items.length > 1) {
        setAddModal({ mode: 'batch', previews: items });
      }
    } catch (err) {
      showToast(formatIpcError(err));
    }
  }, [api, showToast]);

  // Global in-window keyboard shortcuts (PRD 3.3)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (!status.unlocked || e.defaultPrevented || e.isComposing) {
        return;
      }

      const activeTag = (document.activeElement?.tagName ?? '').toLowerCase();
      const inInput = activeTag === 'input' || activeTag === 'textarea' || activeTag === 'select';

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f') {
        if (activeView === 'authenticator' && !anyModalOpen) {
          e.preventDefault();
          setSearchOpen(true);
          searchInputRef.current?.focus();
        }
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'n') {
        if (activeView === 'authenticator' && !anyModalOpen) {
          e.preventDefault();
          setAddModal({ mode: 'manual' });
        }
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'l') {
        if (status.auth_mode === 'master_password') {
          e.preventDefault();
          void handleLock();
        }
        return;
      }

      if (
        (e.ctrlKey || e.metaKey) &&
        e.key.toLowerCase() === 'v' &&
        activeView === 'authenticator' &&
        !inInput &&
        !anyModalOpen
      ) {
        e.preventDefault();
        void handleClipboardQrShortcut();
        return;
      }

      if (e.key === 'Escape') {
        if (contextMenu) {
          setContextMenu(null);
        } else if (snipPreview) {
          setSnipPreview(null);
          void api.cancelScreenSnip();
        } else if (deleteTarget) {
          setDeleteTarget(null);
        } else if (editModal) {
          setEditModal(null);
        } else if (addModal) {
          setAddModal(null);
        } else if (settingsOpen) {
          setSettingsOpen(false);
        } else if (searchOpen) {
          setSearchQuery('');
          setSearchOpen(false);
        } else if (activeView !== 'authenticator' && inInput) {
          (document.activeElement as HTMLElement | null)?.blur();
        } else {
          void api.hideWindow().catch(() => undefined);
        }
        return;
      }

      if (activeView !== 'authenticator') {
        return;
      }

      const searching = document.activeElement === searchInputRef.current;
      if (
        anyModalOpen ||
        contextMenu ||
        (inInput && !searching) ||
        (e.target instanceof Element && e.target.closest('button, a, [contenteditable]')) ||
        visibleAccounts.length === 0
      ) {
        return;
      }

      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        const currentIdx = visibleAccounts.findIndex((a) => a.id === activeId);
        const delta = e.key === 'ArrowDown' ? 1 : -1;
        const nextIdx =
          currentIdx < 0
            ? 0
            : (currentIdx + delta + visibleAccounts.length) % visibleAccounts.length;
        const nextAcc = visibleAccounts[nextIdx];
        setSelectedId(nextAcc.id);
        virtualList.scrollToIndex(nextIdx);
        const focusCard = () => {
          const card = listRef.current?.querySelector<HTMLElement>(
            `[data-account-id="${CSS.escape ? CSS.escape(nextAcc.id) : nextAcc.id}"]`,
          );
          if (!searching) card?.focus({ preventScroll: true });
          card?.scrollIntoView?.({ block: 'nearest' });
        };
        if (virtualList.virtualized) {
          window.requestAnimationFrame(focusCard);
        } else {
          focusCard();
        }
      } else if (e.key === 'Enter' && activeId) {
        e.preventDefault();
        void handleCopyAccount(activeId);
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    status.unlocked,
    status.auth_mode,
    anyModalOpen,
    addModal,
    editModal,
    deleteTarget,
    settingsOpen,
    snipPreview,
    contextMenu,
    activeView,
    searchOpen,
    visibleAccounts,
    activeId,
    api,
    handleLock,
    handleCopyAccount,
    handleClipboardQrShortcut,
    virtualList,
  ]);

  // Dismiss context menu on outside click
  useEffect(() => {
    if (!contextMenu) {
      return;
    }
    const close = () => setContextMenu(null);
    window.addEventListener('mousedown', close);
    return () => window.removeEventListener('mousedown', close);
  }, [contextMenu]);

  const handleUnlock = async (password: string) => {
    try {
      const st = await api.unlockVault(password);
      setStatus(st);
      const list = await api.listAccounts();
      setAccounts(list);
    } catch (err) {
      if (
        err &&
        typeof err === 'object' &&
        'code' in err &&
        ((err as { code?: unknown }).code === 'VAULT_CORRUPTED' ||
          (err as { code?: unknown }).code === 'UNSUPPORTED_SCHEMA_VERSION')
      ) {
        await syncVaultState();
      }
      throw err;
    }
  };

  const handleDismissRecoveryNotice = async () => {
    setStatus((prev) => ({ ...prev, recovery_notice: null }));
    if (api.dismissRecoveryNotice) {
      try {
        await api.dismissRecoveryNotice();
      } catch {
        // Ignore best-effort dismiss error
      }
    }
  };

  const handleRecoverCorruptedFromBackup = async (backupBase64: string, passphrase: string) => {
    if (!api.recoverVaultFromBackup) {
      throw new Error('当前环境不支持崩溃备份恢复');
    }
    const st = await api.recoverVaultFromBackup(backupBase64, passphrase);
    setStatus(st);
    const list = await api.listAccounts();
    setAccounts(list);
    showToast(`已从加密备份恢复 ${list.length} 个账号`);
  };

  const handleResetCorruptedVault = async () => {
    if (!api.resetCorruptedVault) {
      throw new Error('当前环境不支持重置密钥库');
    }
    const st = await api.resetCorruptedVault();
    setStatus(st);
    setAccounts([]);
    showToast('已归档损坏文件并创建空密钥库');
  };

  const handleToggleAlwaysOnTop = async () => {
    try {
      const next = !status.settings.always_on_top;
      const applied = await api.setAlwaysOnTop(next);
      setStatus((prev) => ({
        ...prev,
        settings: { ...prev.settings, always_on_top: applied },
      }));
      showToast(applied ? '已开启窗口置顶' : '已取消窗口置顶');
    } catch (err) {
      showToast(formatIpcError(err));
    }
  };

  const handleAddSingle = async (input: AddAccountInput) => {
    await api.addAccount(input);
    await refreshAccounts();
    showToast('已添加 2FA 账号');
  };

  const handleAddBatch = async (inputs: AddAccountInput[]) => {
    const created = await api.addAccountsBatch(inputs);
    await refreshAccounts();
    showToast(`已导入 ${created.length} 个账号`);
  };

  const handleAddBatchDetailed = async (
    inputs: AddAccountInput[],
    skipInvalid: boolean,
  ): Promise<BatchImportResult> => {
    if (api.addAccountsBatchDetailed) {
      const report = await api.addAccountsBatchDetailed(inputs, skipInvalid);
      if (report.imported.length > 0) {
        await refreshAccounts();
        if (report.skipped_invalid.length > 0) {
          showToast(
            `已导入 ${report.imported.length} 个账号，跳过 ${report.skipped_invalid.length} 条无效条目`,
          );
        } else {
          showToast(`已导入 ${report.imported.length} 个账号`);
        }
      }
      return report;
    }
    const created = await api.addAccountsBatch(inputs);
    await refreshAccounts();
    showToast(`已导入 ${created.length} 个账号`);
    return { imported: created, duplicate_count: 0, skipped_invalid: [] };
  };

  const handleUpdateAccount = async (input: UpdateAccountInput) => {
    await api.updateAccount(input);
    await refreshAccounts();
    showToast('账号信息已更新');
  };

  const handleTogglePin = async (account: AccountOtpView) => {
    try {
      await api.updateAccount({
        id: account.id,
        issuer: account.issuer,
        name: account.name,
        note: account.note,
        pinned: !account.pinned,
      });
      await refreshAccounts();
      showToast(!account.pinned ? '已置顶账号' : '已取消置顶');
    } catch (err) {
      showToast(formatIpcError(err));
    }
  };

  const handleDeleteAccount = async () => {
    if (!deleteTarget) {
      return;
    }
    try {
      await api.deleteAccount(deleteTarget.id);
      setDeleteTarget(null);
      await refreshAccounts();
      showToast('已删除账号');
    } catch (err) {
      showToast(formatIpcError(err));
    }
  };

  const handleIncrementHotp = useCallback(
    async (id: string) => {
      try {
        await api.incrementHotp(id);
        await refreshAccounts();
        showToast('已刷新 HOTP 验证码');
      } catch (err) {
        showToast(formatIpcError(err));
      }
    },
    [api, refreshAccounts, showToast],
  );

  const handleDropReorder = useCallback(
    async (targetId: string) => {
      if (!dragId || dragId === targetId || searchQuery.trim().length > 0) {
        setDragId(null);
        setDragOverId(null);
        return;
      }
      const draggedAcc = accounts.find((a) => a.id === dragId);
      const targetAcc = accounts.find((a) => a.id === targetId);
      if (!draggedAcc || !targetAcc || draggedAcc.pinned !== targetAcc.pinned) {
        setDragId(null);
        setDragOverId(null);
        return;
      }

      const ids = accounts.map((a) => a.id);
      const fromIdx = ids.indexOf(dragId);
      const toIdx = ids.indexOf(targetId);
      if (fromIdx < 0 || toIdx < 0) {
        setDragId(null);
        setDragOverId(null);
        return;
      }
      const nextIds = [...ids];
      const [moved] = nextIds.splice(fromIdx, 1);
      nextIds.splice(toIdx, 0, moved);

      setDragId(null);
      setDragOverId(null);
      try {
        await api.reorderAccounts(nextIds);
        await refreshAccounts();
      } catch (err) {
        showToast(formatIpcError(err));
      }
    },
    [dragId, searchQuery, accounts, api, refreshAccounts, showToast],
  );

  const handleCardSelect = useCallback((id: string) => {
    setSelectedId(id);
  }, []);

  const handleCardCopy = useCallback(
    (id: string) => {
      void handleCopyAccount(id);
    },
    [handleCopyAccount],
  );

  const handleCardIncrementHotp = useCallback(
    (id: string) => {
      void handleIncrementHotp(id);
    },
    [handleIncrementHotp],
  );

  const handleCardOpenContextMenu = useCallback(
    (account: AccountOtpView, x: number, y: number) => {
      setContextMenu({ account, x, y });
    },
    [],
  );

  const handleCardDragStart = useCallback((id: string) => {
    setDragId(id);
  }, []);

  const handleCardDragOver = useCallback(
    (e: React.DragEvent, id: string, canAccept: boolean) => {
      if (canAccept) {
        e.preventDefault();
        setDragOverId(id);
      }
    },
    [],
  );

  const handleCardDrop = useCallback(
    (id: string) => {
      void handleDropReorder(id);
    },
    [handleDropReorder],
  );

  const handleCardDragEnd = useCallback(() => {
    setDragId(null);
    setDragOverId(null);
  }, []);

  const handleStartScreenSnip = async () => {
    try {
      const preview = await api.beginScreenSnip();
      setSnipPreview(preview);
    } catch (err) {
      showToast(formatIpcError(err));
    }
  };

  const handleFinishScreenSnip = async (region: ScreenRegion) => {
    setSnipPreview(null);
    try {
      const items = await api.finishScreenSnip(region);
      setAddModal({ mode: items.length > 1 ? 'batch' : 'manual', previews: items });
    } catch (err) {
      showToast(formatIpcError(err));
    }
  };

  const handleSaveSettings = async (next: VaultSettings) => {
    const saved = await api.updateSettings(next);
    setStatus((prev) => ({ ...prev, settings: saved }));
  };

  const handleSetMasterPassword = async (currentPw: string | null, newPw: string) => {
    const st = await api.setMasterPassword(currentPw, newPw);
    setStatus(st);
  };

  const handleRemoveMasterPassword = async (currentPw: string) => {
    const st = await api.removeMasterPassword(currentPw);
    setStatus(st);
  };

  const handleImportBackup = async (
    base64: string,
    passphrase: string,
    replaceExisting: boolean,
  ) => {
    const count = await api.importBackupBase64(base64, passphrase, replaceExisting);
    await refreshAccounts();
    showToast(`已从加密备份恢复 ${count} 个账号`);
    return count;
  };

  const draggedAcc = useMemo(
    () => (dragId ? accounts.find((a) => a.id === dragId) : undefined),
    [dragId, accounts],
  );

  if (loading) {
    return (
      <div className="app-shell">
        <div className="empty-state">
          <p>正在加载 LiteAuth…</p>
        </div>
      </div>
    );
  }

  if (status.corrupted) {
    return (
      <div className="app-shell">
        <VaultRecoveryView
          message={status.corruption_message}
          onRecoverFromBackup={handleRecoverCorruptedFromBackup}
          onResetEmptyVault={handleResetCorruptedVault}
        />
        <SnackBar message={toast} />
      </div>
    );
  }

  if (!status.unlocked) {
    return (
      <div className="app-shell">
        <LockScreen onUnlock={handleUnlock} />
        <SnackBar message={toast} />
      </div>
    );
  }

  const canDrag = searchQuery.trim().length === 0;

  return (
    <div className="app-shell">
      <TopBar
        activeView={activeView}
        searchInputRef={searchInputRef}
        searchQuery={searchQuery}
        searchOpen={searchOpen}
        modalOpen={anyModalOpen}
        alwaysOnTop={status.settings.always_on_top}
        canLock={status.auth_mode === 'master_password'}
        onViewChange={handleViewChange}
        onSearchOpenChange={setSearchOpen}
        onSearchChange={(query) => {
          setSearchQuery(query);
          setSelectedId(null);
        }}
        onToggleAlwaysOnTop={() => void handleToggleAlwaysOnTop()}
        onOpenSettings={() => setSettingsOpen(true)}
        onLock={() => void handleLock()}
      />

      {status.recovery_notice && (
        <div className="recovery-notice-banner" role="alert" data-testid="recovery-notice-banner">
          <span>{status.recovery_notice.message}</span>
          <button
            type="button"
            className="base64-chip-btn"
            onClick={() => void handleDismissRecoveryNotice()}
          >
            我知道了
          </button>
        </div>
      )}

      {activeView === 'base64' ? (
        <Base64DecoderView
          onNotify={showToast}
          sessionState={base64Session}
          onSessionStateChange={setBase64Session}
          onCopyText={api.copyPlainText}
          onReadClipboardText={api.readClipboardText}
        />
      ) : (
        <>
          <main ref={listRef} className="account-list" role="list" aria-label="2FA 账号列表">
            {visibleAccounts.length === 0 ? (
              <EmptyState
                hasSearchQuery={searchQuery.trim().length > 0}
                onAddClick={() => setAddModal({ mode: 'manual' })}
              />
            ) : (
              <>
                {virtualList.topSpacerHeight > 0 && (
                  <div
                    aria-hidden="true"
                    style={{ height: virtualList.topSpacerHeight, flexShrink: 0 }}
                  />
                )}
                {renderedAccounts.map((acc) => {
                  const canAcceptDrop =
                    canDrag &&
                    Boolean(draggedAcc) &&
                    draggedAcc?.id !== acc.id &&
                    draggedAcc?.pinned === acc.pinned;
                  return (
                    <AccountCard
                      key={acc.id}
                      account={acc}
                      nowMs={nowMs}
                      selected={activeId === acc.id}
                      privacyMask={status.settings.privacy_mask}
                      draggableEnabled={canDrag}
                      isDragging={dragId === acc.id}
                      isDragOver={dragOverId === acc.id && canAcceptDrop}
                      canAcceptDrop={canAcceptDrop}
                      onSelect={handleCardSelect}
                      onCopy={handleCardCopy}
                      onIncrementHotp={handleCardIncrementHotp}
                      onOpenContextMenu={handleCardOpenContextMenu}
                      onDragStart={handleCardDragStart}
                      onDragOver={handleCardDragOver}
                      onDrop={handleCardDrop}
                      onDragEnd={handleCardDragEnd}
                    />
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

          <FabMenu
            onSelectMode={(mode) => setAddModal({ mode })}
            onStartScreenSnip={() => void handleStartScreenSnip()}
          />
        </>
      )}

      {contextMenu && (
        <div
          className="dropdown-menu"
          style={{
            left: Math.min(contextMenu.x, Math.max(8, window.innerWidth - 184)),
            top: Math.min(contextMenu.y, Math.max(8, window.innerHeight - 170)),
          }}
          role="menu"
          onMouseDown={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            className="dropdown-item"
            role="menuitem"
            onClick={() => {
              const target = contextMenu.account;
              setContextMenu(null);
              setEditModal({ account: target, revealOpen: false });
            }}
          >
            编辑名称与备注
          </button>
          <button
            type="button"
            className="dropdown-item"
            role="menuitem"
            onClick={() => {
              const target = contextMenu.account;
              setContextMenu(null);
              void handleTogglePin(target);
            }}
          >
            {contextMenu.account.pinned ? '取消置顶' : '置顶此账号'}
          </button>
          <button
            type="button"
            className="dropdown-item"
            role="menuitem"
            onClick={() => {
              const target = contextMenu.account;
              setContextMenu(null);
              setEditModal({ account: target, revealOpen: true });
            }}
          >
            查看密钥 / 导出二维码
          </button>
          <button
            type="button"
            className="dropdown-item danger"
            role="menuitem"
            onClick={() => {
              const target = contextMenu.account;
              setContextMenu(null);
              setDeleteTarget(target);
            }}
          >
            删除账号
          </button>
        </div>
      )}

      {addModal && (
        <AddAccountModal
          initialMode={addModal.mode}
          initialPreviews={addModal.previews}
          onClose={() => setAddModal(null)}
          onAddSingle={handleAddSingle}
          onAddBatch={handleAddBatch}
          onAddBatchDetailed={handleAddBatchDetailed}
          onParseUri={(uri) => api.parseUri(uri)}
          onParseUriDetailed={api.parseUriDetailed ? (uri) => api.parseUriDetailed!(uri) : undefined}
          onDecodeQrImage={(b64) => api.decodeQrImageBase64(b64)}
          onDecodeClipboardQr={() => api.decodeQrFromClipboard()}
          onImportBackup={handleImportBackup}
        />
      )}

      {editModal && (
        <EditAccountModal
          account={editModal.account}
          authMode={status.auth_mode}
          initialRevealOpen={editModal.revealOpen}
          onClose={() => setEditModal(null)}
          onSave={handleUpdateAccount}
          onRevealSecret={(id, pw) => api.revealAccountSecret(id, pw)}
        />
      )}

      {deleteTarget && (
        <ConfirmDeleteDialog
          account={deleteTarget}
          onCancel={() => setDeleteTarget(null)}
          onConfirm={handleDeleteAccount}
        />
      )}

      {settingsOpen && (
        <SettingsModal
          settings={status.settings}
          authMode={status.auth_mode}
          portableMode={status.portable_mode}
          onClose={() => setSettingsOpen(false)}
          onSaveSettings={handleSaveSettings}
          onSetMasterPassword={handleSetMasterPassword}
          onRemoveMasterPassword={handleRemoveMasterPassword}
          onExportBackup={(pass) => api.exportBackupBase64(pass)}
          onNotify={showToast}
        />
      )}

      {snipPreview && (
        <ScreenSnipOverlay
          preview={snipPreview}
          onCancel={() => {
            setSnipPreview(null);
            void api.cancelScreenSnip();
          }}
          onSelectRegion={handleFinishScreenSnip}
        />
      )}

      <SnackBar message={toast} />
    </div>
  );
};

export default App;
