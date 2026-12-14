import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import { CountdownTimer } from './CountdownTimer';
import { computeCountdown } from '../hooks/useOtpClock';
import type { AccountOtpView } from '../types/otp';

const baseAccount: AccountOtpView = {
  id: 'a1',
  issuer: 'GitHub',
  name: 'alice',
  note: '',
  otp_type: 'totp',
  algorithm: 'SHA1',
  digits: 6,
  period: 30,
  counter: 0,
  pinned: false,
  order: 0,
  last_used_at: 0,
  created_at: 1,
  updated_at: 1,
  code: '482910',
  remaining_ms: 20_000,
  period_ms: 30_000,
  is_expiring: false,
};

describe('CountdownTimer & computeCountdown', () => {
  it('switches to expiring state at <= 5000ms remaining', () => {
    const safe = computeCountdown(baseAccount, 84_999);
    expect(safe.remainingMs).toBe(5_001);
    expect(safe.isExpiring).toBe(false);

    const warn = computeCountdown(baseAccount, 85_000);
    expect(warn.remainingMs).toBe(5_000);
    expect(warn.isExpiring).toBe(true);
  });

  it('renders warning color token when expiring', () => {
    const { container, rerender } = render(
      <CountdownTimer progress={0.6} remainingSeconds={18} isExpiring={false} />,
    );
    expect(screen.getByRole('timer')).toHaveAttribute('data-expiring', 'false');
    expect(container.querySelector('path')).toHaveAttribute('fill', 'var(--color-primary)');

    rerender(<CountdownTimer progress={0.15} remainingSeconds={4} isExpiring={true} />);
    expect(screen.getByRole('timer')).toHaveAttribute('data-expiring', 'true');
    expect(container.querySelector('path')).toHaveAttribute('fill', 'var(--color-warning)');
  });
});
