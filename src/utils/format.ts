import type { AccountOtpView, ErrorCode, IpcError } from '../types/otp';

export const WARNING_THRESHOLD_MS = 5_000;

/**
 * Formats an OTP code into Google Authenticator digit groups:
 * 6 digits -> "XXX XXX", 8 digits -> "XXXX XXXX".
 * Supports privacy mask ("••• •••" / "•••• ••••").
 */
export function formatOtpCode(code: string, masked = false): string {
  const digits = code.replace(/\s+/g, '');
  if (masked) {
    return digits.length >= 8 ? '•••• ••••' : '••• •••';
  }
  if (digits.length === 6) {
    return `${digits.slice(0, 3)} ${digits.slice(3)}`;
  }
  if (digits.length === 8) {
    return `${digits.slice(0, 4)} ${digits.slice(4)}`;
  }
  return digits;
}

/**
 * Unified account title rule (PRD 3.2):
 * Both issuer & name -> "Issuer (Name)"
 * Only one present -> that value directly
 */
export function formatAccountTitle(issuer: string, name: string): string {
  const cleanIssuer = issuer.trim();
  const cleanName = name.trim();
  if (cleanIssuer && cleanName) {
    return `${cleanIssuer} (${cleanName})`;
  }
  return cleanIssuer || cleanName || '未命名账号';
}

/**
 * Case-insensitive search across issuer, account name, and note.
 */
export function filterAccounts(accounts: AccountOtpView[], query: string): AccountOtpView[] {
  const normalized = query.trim().toLowerCase();
  if (!normalized) {
    return accounts;
  }
  return accounts.filter((acc) => {
    const haystack = `${acc.issuer} ${acc.name} ${acc.note}`.toLowerCase();
    return haystack.includes(normalized);
  });
}

export const MIN_BASE32_SECRET_CHARS = 16;

/**
 * Normalizes Base32 secret input in the UI (strips spaces/hyphens, uppercases) for display feedback.
 */
export function normalizeSecretPreview(raw: string): string {
  return raw.replace(/[\s-]+/g, '').toUpperCase();
}

/**
 * Provides immediate, detailed client-side validation feedback for Base32 secrets
 * matching the Rust backend rules (illegal characters vs length < 16 chars / 80 bits).
 */
export function validateBase32SecretInput(raw: string): string | null {
  const normalized = normalizeSecretPreview(raw);
  const unpadded = normalized.replace(/=+$/, '');
  if (!unpadded) {
    return '请填写有效的 Base32 密钥';
  }
  if (!/^[A-Z2-7]+$/.test(unpadded)) {
    return '密钥包含非法字符（仅允许 Base32 字符 A-Z 与 2-7）';
  }
  if (unpadded.length < MIN_BASE32_SECRET_CHARS) {
    return '密钥太短（去除填充后至少需要 16 位有效字符 / 80 bit）';
  }
  return null;
}

/**
 * Sorts accounts for the tray quick-search popup:
 * - `sortRecent = true`: most recently copied first (`last_used_at` desc), then pinned & manual order.
 * - `sortRecent = false`: strictly follows main window order (pinned, then manual order).
 */
export function sortAccountsForPopup(
  accounts: AccountOtpView[],
  sortRecent: boolean,
): AccountOtpView[] {
  return [...accounts].sort((a, b) => {
    if (sortRecent) {
      if (b.last_used_at !== a.last_used_at) {
        return b.last_used_at - a.last_used_at;
      }
    }
    if (a.pinned !== b.pinned) {
      return Number(b.pinned) - Number(a.pinned);
    }
    if (a.order !== b.order) {
      return a.order - b.order;
    }
    return a.created_at - b.created_at;
  });
}

const ERROR_MESSAGES: Record<ErrorCode, string> = {
  INVALID_INPUT: '输入参数无效，请检查后重试',
  INVALID_SECRET: 'Base32 密钥格式无效（仅允许 A-Z 与 2-7）',
  INVALID_SECRET_CHARS: '密钥包含非法字符（仅允许 Base32 字符 A-Z 与 2-7）',
  SECRET_TOO_SHORT: '密钥太短（去除填充后至少需要 16 位有效字符 / 80 bit）',
  DUPLICATE_ACCOUNT: '这个密钥已经添加过了',
  INVALID_URI: '无法解析该 otpauth:// 链接，请检查格式',
  INVALID_MIGRATION_DATA: '无法解析 Google Authenticator 迁移数据',
  QR_DECODE_FAILED: '未能从图片中识别到有效的 2FA 二维码',
  QR_ENCODE_FAILED: '生成二维码失败',
  VAULT_LOCKED: '应用已锁定，请先解锁',
  WRONG_PASSWORD: '密码错误，请重试',
  VAULT_CORRUPTED: '本地数据校验失败或文件已损坏',
  UNSUPPORTED_SCHEMA_VERSION: '数据文件版本高于当前客户端，请升级 LiteAuth',
  ACCOUNT_NOT_FOUND: '未找到指定账号',
  CRYPTO_ERROR: '加密处理失败',
  IO_ERROR: '读写本地文件失败',
  SYSTEM_ERROR: '系统操作失败',
};

export function formatIpcError(err: unknown): string {
  if (err && typeof err === 'object' && 'code' in err) {
    const ipc = err as Partial<IpcError>;
    // Preserve detailed per-entry batch/migration messages when present (never contains secrets)
    if (
      (ipc.code === 'INVALID_INPUT' || ipc.code === 'INVALID_MIGRATION_DATA') &&
      typeof ipc.message === 'string' &&
      ipc.message.includes('第 ')
    ) {
      return ipc.message.replace(/^Invalid (input|migration payload):\s*/i, '');
    }
    if (ipc.code && ipc.code in ERROR_MESSAGES) {
      return ERROR_MESSAGES[ipc.code];
    }
  }
  if (err instanceof Error && err.message) {
    return err.message;
  }
  return '操作失败，请重试';
}
