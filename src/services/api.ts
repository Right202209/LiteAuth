import { invoke } from '@tauri-apps/api/core';
import type {
  AccountOtpView,
  AddAccountInput,
  CopyOtpResult,
  ParsedAccountPreview,
  RevealedAccountSecret,
  ScreenCapturePreview,
  ScreenRegion,
  SystemClockInfo,
  UpdateAccountInput,
  VaultSettings,
  VaultStatus,
} from '../types/otp';

export type MainWindowAction = 'add' | 'settings';

export interface LiteAuthApi {
  getVaultStatus(): Promise<VaultStatus>;
  unlockVault(password: string | null): Promise<VaultStatus>;
  lockVault(): Promise<VaultStatus>;
  listAccounts(): Promise<AccountOtpView[]>;
  listQuickAccounts(): Promise<AccountOtpView[]>;
  addAccount(input: AddAccountInput): Promise<AccountOtpView>;
  addAccountsBatch(inputs: AddAccountInput[]): Promise<AccountOtpView[]>;
  updateAccount(input: UpdateAccountInput): Promise<AccountOtpView>;
  deleteAccount(id: string): Promise<void>;
  reorderAccounts(orderedIds: string[]): Promise<void>;
  incrementHotp(id: string): Promise<AccountOtpView>;
  copyAccountOtp(id: string): Promise<CopyOtpResult>;
  revealAccountSecret(id: string, masterPassword: string | null): Promise<RevealedAccountSecret>;
  parseUri(rawUri: string): Promise<ParsedAccountPreview[]>;
  decodeQrImageBase64(imageBase64: string): Promise<ParsedAccountPreview[]>;
  decodeQrFromClipboard(): Promise<ParsedAccountPreview[]>;
  beginScreenSnip(): Promise<ScreenCapturePreview>;
  finishScreenSnip(region: ScreenRegion): Promise<ParsedAccountPreview[]>;
  cancelScreenSnip(): Promise<void>;
  setMasterPassword(currentPassword: string | null, newPassword: string): Promise<VaultStatus>;
  removeMasterPassword(currentPassword: string): Promise<VaultStatus>;
  updateSettings(settings: VaultSettings): Promise<VaultSettings>;
  setAlwaysOnTop(enabled: boolean): Promise<boolean>;
  hideWindow(): Promise<void>;
  hideQuickPopup(): Promise<void>;
  openMainWindow(action?: MainWindowAction | null): Promise<void>;
  quitApp(): Promise<void>;
  exportBackupBase64(passphrase: string): Promise<string>;
  importBackupBase64(
    backupBase64: string,
    passphrase: string,
    replaceExisting: boolean,
  ): Promise<number>;
  getSystemClock(): Promise<SystemClockInfo>;
}

export const tauriApi: LiteAuthApi = {
  getVaultStatus: () => invoke<VaultStatus>('get_vault_status'),
  unlockVault: (password) => invoke<VaultStatus>('unlock_vault', { password }),
  lockVault: () => invoke<VaultStatus>('lock_vault'),
  listAccounts: () => invoke<AccountOtpView[]>('list_accounts'),
  listQuickAccounts: () => invoke<AccountOtpView[]>('list_quick_accounts'),
  addAccount: (input) => invoke<AccountOtpView>('add_account', { input }),
  addAccountsBatch: (inputs) => invoke<AccountOtpView[]>('add_accounts_batch', { inputs }),
  updateAccount: (input) => invoke<AccountOtpView>('update_account', { input }),
  deleteAccount: (id) => invoke<void>('delete_account', { id }),
  reorderAccounts: (orderedIds) =>
    invoke<void>('reorder_accounts', { orderedIds }),
  incrementHotp: (id) => invoke<AccountOtpView>('increment_hotp', { id }),
  copyAccountOtp: (id) => invoke<CopyOtpResult>('copy_account_otp', { id }),
  revealAccountSecret: (id, masterPassword) =>
    invoke<RevealedAccountSecret>('reveal_account_secret', { id, masterPassword }),
  parseUri: (rawUri) => invoke<ParsedAccountPreview[]>('parse_uri', { rawUri }),
  decodeQrImageBase64: (imageBase64) =>
    invoke<ParsedAccountPreview[]>('decode_qr_image_base64', { imageBase64 }),
  decodeQrFromClipboard: () => invoke<ParsedAccountPreview[]>('decode_qr_from_clipboard'),
  beginScreenSnip: () => invoke<ScreenCapturePreview>('begin_screen_snip'),
  finishScreenSnip: (region) => invoke<ParsedAccountPreview[]>('finish_screen_snip', { region }),
  cancelScreenSnip: () => invoke<void>('cancel_screen_snip'),
  setMasterPassword: (currentPassword, newPassword) =>
    invoke<VaultStatus>('set_master_password', { currentPassword, newPassword }),
  removeMasterPassword: (currentPassword) =>
    invoke<VaultStatus>('remove_master_password', { currentPassword }),
  updateSettings: (settings) => invoke<VaultSettings>('update_settings', { settings }),
  setAlwaysOnTop: (enabled) => invoke<boolean>('set_always_on_top', { enabled }),
  hideWindow: () => invoke<void>('hide_window'),
  hideQuickPopup: () => invoke<void>('hide_quick_popup'),
  openMainWindow: (action = null) => invoke<void>('open_main_window', { action }),
  quitApp: () => invoke<void>('quit_app'),
  exportBackupBase64: (passphrase) => invoke<string>('export_backup_base64', { passphrase }),
  importBackupBase64: (backupBase64, passphrase, replaceExisting) =>
    invoke<number>('import_backup_base64', { backupBase64, passphrase, replaceExisting }),
  getSystemClock: () => invoke<SystemClockInfo>('get_system_clock'),
};
