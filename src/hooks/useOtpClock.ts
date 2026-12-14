import { useEffect, useRef, useState } from 'react';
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
 * Drives smooth TOTP countdown animations (100ms while visible; stops interval completely
 * when hidden to tray for ~0% idle CPU) and triggers `onBoundaryCrossed` across TOTP steps.
 */
export function useOtpClock(
  accounts: AccountOtpView[],
  enabled: boolean,
  onBoundaryCrossed: () => void,
): number {
  const [nowMs, setNowMs] = useState<number>(() => Date.now());
  const onBoundaryRef = useRef(onBoundaryCrossed);
  onBoundaryRef.current = onBoundaryCrossed;

  const periodsRef = useRef<number[]>([]);
  periodsRef.current = Array.from(
    new Set(accounts.filter((a) => a.otp_type === 'totp' && a.period > 0).map((a) => a.period)),
  );

  useEffect(() => {
    if (!enabled) {
      return;
    }

    let lastNow = Date.now();
    let intervalId: number | null = null;
    let followupTimer: number | null = null;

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
        // Safety follow-up 150ms past boundary in case WebView2's Date.now() ticked slightly ahead of Rust
        if (followupTimer !== null) {
          window.clearTimeout(followupTimer);
        }
        followupTimer = window.setTimeout(() => {
          followupTimer = null;
          onBoundaryRef.current();
        }, 150);
      }
    };

    const startInterval = () => {
      if (intervalId === null) {
        intervalId = window.setInterval(tick, 100);
      }
    };

    const stopInterval = () => {
      if (intervalId !== null) {
        window.clearInterval(intervalId);
        intervalId = null;
      }
    };

    if (!document.hidden) {
      startInterval();
    }

    const onVisibility = () => {
      if (document.hidden) {
        stopInterval();
      } else {
        const current = Date.now();
        lastNow = current;
        setNowMs(current);
        onBoundaryRef.current();
        startInterval();
      }
    };
    document.addEventListener('visibilitychange', onVisibility);

    return () => {
      stopInterval();
      if (followupTimer !== null) {
        window.clearTimeout(followupTimer);
      }
      document.removeEventListener('visibilitychange', onVisibility);
    };
  }, [enabled]);

  return nowMs;
}
