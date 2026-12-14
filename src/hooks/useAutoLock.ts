import { useEffect, useRef } from 'react';

/**
 * Locks the vault automatically after `timeoutMinutes` of user inactivity using wall-clock
 * timestamps so tray hiding, sleep, or hibernation can never bypass the timeout.
 */
export function useAutoLock(
  enabled: boolean,
  timeoutMinutes: number,
  onLock: () => void,
): void {
  const onLockRef = useRef(onLock);
  onLockRef.current = onLock;

  useEffect(() => {
    if (!enabled || timeoutMinutes <= 0) {
      return;
    }

    const durationMs = timeoutMinutes * 60 * 1_000;
    let lastActivityMs = Date.now();
    let locked = false;

    const triggerLockIfExpired = (): boolean => {
      if (locked) {
        return true;
      }
      if (Date.now() - lastActivityMs >= durationMs) {
        locked = true;
        onLockRef.current();
        return true;
      }
      return false;
    };

    const recordActivity = () => {
      if (!triggerLockIfExpired()) {
        lastActivityMs = Date.now();
      }
    };

    const onVisibilityOrFocus = () => {
      if (!document.hidden) {
        triggerLockIfExpired();
      }
    };

    const interval = window.setInterval(triggerLockIfExpired, 10_000);
    const activityEvents: (keyof WindowEventMap)[] = ['pointerdown', 'keydown', 'wheel'];
    activityEvents.forEach((evt) =>
      window.addEventListener(evt, recordActivity, { passive: true }),
    );
    window.addEventListener('focus', onVisibilityOrFocus);
    document.addEventListener('visibilitychange', onVisibilityOrFocus);

    return () => {
      window.clearInterval(interval);
      activityEvents.forEach((evt) => window.removeEventListener(evt, recordActivity));
      window.removeEventListener('focus', onVisibilityOrFocus);
      document.removeEventListener('visibilitychange', onVisibilityOrFocus);
    };
  }, [enabled, timeoutMinutes]);
}
