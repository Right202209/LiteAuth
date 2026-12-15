import { useEffect, useMemo, useRef, useState } from 'react';
import type { AccountOtpView } from '../types/otp';
import { WARNING_THRESHOLD_MS } from '../utils/format';

export interface LiveCountdown {
  remainingMs: number;
  periodMs: number;
  progress: number;
  isExpiring: boolean;
}

/**
 * Computes live millisecond-precise countdown for a TOTP account given current `nowMs`.
 */
export function computeCountdown(account: AccountOtpView, nowMs: number): LiveCountdown {
  if (account.otp_type !== 'totp' || account.period <= 0) {
    return { remainingMs: 0, periodMs: 0, progress: 0, isExpiring: false };
  }
  const periodMs = account.period * 1_000;
  const elapsedMs = ((nowMs % periodMs) + periodMs) % periodMs;
  const remainingMs = periodMs - elapsedMs;
  return {
    remainingMs,
    periodMs,
    progress: Math.max(0, Math.min(1, remainingMs / periodMs)),
    isExpiring: remainingMs <= WARNING_THRESHOLD_MS,
  };
}

/**
 * Drives TOTP countdown updates on whole-second boundaries (1 Hz while visible;
 * stops completely when disabled, hidden, or when no TOTP accounts exist) and
 * triggers `onBoundaryCrossed` across TOTP step transitions.
 */
export function useOtpClock(
  accounts: AccountOtpView[],
  enabled: boolean,
  onBoundaryCrossed: () => void,
): number {
  const [nowMs, setNowMs] = useState<number>(() => Date.now());
  const onBoundaryRef = useRef(onBoundaryCrossed);
  onBoundaryRef.current = onBoundaryCrossed;

  const uniquePeriods = useMemo(() => {
    const set = new Set<number>();
    for (let i = 0; i < accounts.length; i += 1) {
      const a = accounts[i];
      if (a.otp_type === 'totp' && a.period > 0) {
        set.add(a.period);
      }
    }
    return Array.from(set);
  }, [accounts]);

  const periodsRef = useRef<number[]>(uniquePeriods);
  periodsRef.current = uniquePeriods;
  const hasTotp = uniquePeriods.length > 0;

  useEffect(() => {
    if (!enabled || !hasTotp) {
      return;
    }

    let lastNow = Date.now();
    let nextTickTimer: number | null = null;
    let followupTimer: number | null = null;

    const clearTick = () => {
      if (nextTickTimer !== null) {
        window.clearTimeout(nextTickTimer);
        nextTickTimer = null;
      }
    };

    const scheduleNextTick = () => {
      clearTick();
      if (document.hidden) {
        return;
      }
      const current = Date.now();
      // Align ticks to whole-second boundaries (+10ms buffer) for crisp 1 Hz countdown updates
      const delayMs = 1_000 - (current % 1_000) + 10;
      nextTickTimer = window.setTimeout(() => {
        nextTickTimer = null;
        tick();
        scheduleNextTick();
      }, delayMs);
    };

    const tick = () => {
      const current = Date.now();
      const crossed = periodsRef.current.some((periodSec) => {
        const periodMs = periodSec * 1_000;
        return Math.floor(lastNow / periodMs) !== Math.floor(current / periodMs);
      });
      lastNow = current;
      setNowMs(current);
      if (crossed) {
        onBoundaryRef.current();
        // Safety follow-up 150ms past boundary in case WebView clock ticked slightly ahead of Rust
        if (followupTimer !== null) {
          window.clearTimeout(followupTimer);
        }
        followupTimer = window.setTimeout(() => {
          followupTimer = null;
          onBoundaryRef.current();
        }, 150);
      }
    };

    setNowMs(lastNow);
    if (!document.hidden) {
      scheduleNextTick();
    }

    const onVisibility = () => {
      if (document.hidden) {
        clearTick();
      } else {
        const current = Date.now();
        lastNow = current;
        setNowMs(current);
        onBoundaryRef.current();
        scheduleNextTick();
      }
    };
    document.addEventListener('visibilitychange', onVisibility);

    return () => {
      clearTick();
      if (followupTimer !== null) {
        window.clearTimeout(followupTimer);
      }
      document.removeEventListener('visibilitychange', onVisibility);
    };
  }, [enabled, hasTotp]);

  return nowMs;
}
