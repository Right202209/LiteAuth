import React from 'react';

interface CountdownTimerProps {
  /** Fraction of period remaining in [0, 1]. */
  progress: number;
  remainingSeconds: number;
  isExpiring: boolean;
  size?: number;
}

/**
 * Google Authenticator-style solid circular pie countdown timer.
 * Smoothly shrinks clockwise and turns warning red when <= 5s remain.
 */
export const CountdownTimer: React.FC<CountdownTimerProps> = React.memo(({
  progress,
  remainingSeconds,
  isExpiring,
  size = 26,
}) => {
  const clamped = Math.max(0, Math.min(1, progress));
  const radius = Math.max(4, size / 2 - 2);
  const cx = size / 2;
  const cy = size / 2;

  // Sweep angle for remaining wedge (clockwise from 12 o'clock)
  const angle = clamped * 2 * Math.PI;
  const startX = cx;
  const startY = cy - radius;
  const endX = cx + radius * Math.sin(angle);
  const endY = cy - radius * Math.cos(angle);
  const largeArc = clamped > 0.5 ? 1 : 0;

  const wedgePath =
    clamped >= 0.999
      ? ''
      : clamped <= 0.001
        ? ''
        : `M ${cx} ${cy} L ${startX} ${startY} A ${radius} ${radius} 0 ${largeArc} 1 ${endX.toFixed(2)} ${endY.toFixed(2)} Z`;

  const fillColor = isExpiring ? 'var(--color-warning)' : 'var(--color-primary)';

  return (
    <span
      className="timer-wrap"
      role="timer"
      aria-label={`剩余 ${remainingSeconds} 秒`}
      data-expiring={isExpiring ? 'true' : 'false'}
      title={`剩余 ${remainingSeconds} 秒`}
    >
      <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`}>
        <circle cx={cx} cy={cy} r={radius} fill="var(--color-timer-track)" />
        {clamped >= 0.999 ? (
          <circle cx={cx} cy={cy} r={radius} fill={fillColor} />
        ) : (
          wedgePath && <path d={wedgePath} fill={fillColor} />
        )}
      </svg>
    </span>
  );
});
CountdownTimer.displayName = 'CountdownTimer';
