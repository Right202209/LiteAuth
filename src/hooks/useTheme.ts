import { useEffect } from 'react';
import type { ThemeMode } from '../types/otp';

export function useTheme(theme: ThemeMode): void {
  useEffect(() => {
    const root = document.documentElement;
    const media =
      typeof window !== 'undefined' && typeof window.matchMedia === 'function'
        ? window.matchMedia('(prefers-color-scheme: dark)')
        : null;

    const applyTheme = () => {
      if (theme === 'light' || theme === 'dark') {
        root.setAttribute('data-theme', theme);
        return;
      }
      const prefersDark = media ? media.matches : false;
      root.setAttribute('data-theme', prefersDark ? 'dark' : 'light');
    };

    applyTheme();
    if (!media) {
      return;
    }

    const listener = () => {
      if (theme === 'system') {
        applyTheme();
      }
    };
    media.addEventListener('change', listener);
    return () => media.removeEventListener('change', listener);
  }, [theme]);
}
