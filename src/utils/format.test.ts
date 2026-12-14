import { describe, expect, it } from 'vitest';
import type { AccountOtpView } from '../types/otp';
import {
  filterAccounts,
  formatAccountTitle,
  formatIpcError,
  formatOtpCode,
  normalizeSecretPreview,
  sortAccountsForPopup,
  validateBase32SecretInput,
} from './format';

describe('formatOtpCode', () => {
  it('formats 6-digit and 8-digit OTP codes with Google Authenticator spacing', () => {
    expect(formatOtpCode('482910')).toBe('482 910');
    expect(formatOtpCode('12345678')).toBe('1234 5678');
    expect(formatOtpCode('482 910')).toBe('482 910');
  });

  it('masks codes cleanly in privacy mask mode', () => {
    expect(formatOtpCode('482910', true)).toBe('••• •••');
    expect(formatOtpCode('12345678', true)).toBe('•••• ••••');
  });
});

describe('formatAccountTitle', () => {
  it('follows Issuer (Name) rule when both fields exist', () => {
    expect(formatAccountTitle('GitHub', 'alice@example.com')).toBe('GitHub (alice@example.com)');
  });

  it('displays single non-empty field or fallback', () => {
    expect(formatAccountTitle('', 'AWS Production')).toBe('AWS Production');
    expect(formatAccountTitle('Google', '')).toBe('Google');
    expect(formatAccountTitle(' ', ' ')).toBe('未命名账号');
  });
});

describe('filterAccounts', () => {
  const sample: AccountOtpView[] = [
    {
      id: '1',
      issuer: 'GitHub',
      name: 'alice@example.com',
      note: '个人主号',
      otp_type: 'totp',
      algorithm: 'SHA1',
      digits: 6,
      period: 30,
      counter: 0,
      pinned: false,
      order: 0,
      last_used_at: 100,
      created_at: 1,
      updated_at: 1,
      code: '482910',
      remaining_ms: 18_000,
      period_ms: 30_000,
      is_expiring: false,
    },
    {
      id: '2',
      issuer: 'AWS',
      name: 'prod-root',
      note: '线上集群',
      otp_type: 'totp',
      algorithm: 'SHA1',
      digits: 6,
      period: 30,
      counter: 0,
      pinned: false,
      order: 1,
      last_used_at: 500,
      created_at: 2,
      updated_at: 2,
      code: '114829',
      remaining_ms: 18_000,
      period_ms: 30_000,
      is_expiring: false,
    },
  ];

  it('filters case-insensitively by issuer, name, and note', () => {
    expect(filterAccounts(sample, '')).toHaveLength(2);
    expect(filterAccounts(sample, 'github')).toHaveLength(1);
    expect(filterAccounts(sample, 'PROD-ROOT')).toHaveLength(1);
    expect(filterAccounts(sample, '线上')).toHaveLength(1);
    expect(filterAccounts(sample, 'nonexistent')).toHaveLength(0);
  });

  it('sorts popup accounts by manual order or recently used', () => {
    expect(sortAccountsForPopup(sample, false).map((a) => a.id)).toEqual(['1', '2']);
    expect(sortAccountsForPopup(sample, true).map((a) => a.id)).toEqual(['2', '1']);
  });
});

describe('normalizeSecretPreview, validateBase32SecretInput & formatIpcError', () => {
  it('strips spaces/hyphens and uppercases Base32 preview', () => {
    expect(normalizeSecretPreview(' jbsw-y3dp ehpk 3pxp ')).toBe('JBSWY3DPEHPK3PXP');
  });

  it('distinguishes illegal Base32 characters from short secrets', () => {
    expect(validateBase32SecretInput('JBSW Y3DP-EHPK 3PXP==')).toBeNull();
    expect(validateBase32SecretInput('INVALID!0189AAAA')).toContain('非法字符');
    expect(validateBase32SecretInput('JBSWY3DP')).toContain('密钥太短');
  });

  it('maps structured IPC error codes to safe localized messages', () => {
    expect(formatIpcError({ code: 'INVALID_SECRET', message: 'raw' })).toContain('Base32');
    expect(formatIpcError({ code: 'INVALID_SECRET_CHARS', message: 'raw' })).toContain('非法字符');
    expect(formatIpcError({ code: 'SECRET_TOO_SHORT', message: 'raw' })).toContain('密钥太短');
    expect(formatIpcError({ code: 'DUPLICATE_ACCOUNT', message: 'raw' })).toContain('已经添加过');
    expect(formatIpcError({ code: 'WRONG_PASSWORD', message: 'raw' })).toContain('密码错误');
    expect(formatIpcError(new Error('network disabled'))).toBe('network disabled');
  });
});
