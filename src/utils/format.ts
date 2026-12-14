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

/**
 * Normalizes Base32 secret input in the UI (strips spaces/hyphens, uppercases) for display feedback.
 */
export function normalizeSecretPreview(raw: string): string {
  return raw.replace(/[\s-]+/g, '').toUpperCase();
}

const ERROR_MESSAGES: Record<ErrorCode, string> = {
  INVALID_INPUT: '输入参数无效，请检查后重试',
  INVALID_SECRET: 'Base32 密钥格式无效（仅允许 A-Z 与 2-7）',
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
    if (ipc.code && ipc.code in ERROR_MESSAGES) {
      return ERROR_MESSAGES[ipc.code];
    }
  }
  if (err instanceof Error && err.message) {
    return err.message;
  }
  return '操作失败，请重试';
}
