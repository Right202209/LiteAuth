import { describe, expect, it } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { useVirtualList } from './useVirtualList';

describe('useVirtualList', () => {
  it('disables virtualization below threshold so small lists render directly', () => {
    const container = document.createElement('div');
    const ref = { current: container };

    const { result } = renderHook(() =>
      useVirtualList({
        itemCount: 20,
        estimatedItemHeight: 96,
        containerRef: ref,
        virtualizeThreshold: 60,
      }),
    );

    expect(result.current.virtualized).toBe(false);
    expect(result.current.startIndex).toBe(0);
    expect(result.current.endIndex).toBe(20);
    expect(result.current.topSpacerHeight).toBe(0);
    expect(result.current.bottomSpacerHeight).toBe(0);
  });

  it('virtualizes large lists and updates visible slice on scrollToIndex', () => {
    const container = document.createElement('div');
    Object.defineProperty(container, 'clientHeight', { value: 500, configurable: true });
    const ref = { current: container };

    const { result } = renderHook(() =>
      useVirtualList({
        itemCount: 1_000,
        estimatedItemHeight: 100,
        containerRef: ref,
        overscan: 2,
        virtualizeThreshold: 60,
      }),
    );

    expect(result.current.virtualized).toBe(true);
    expect(result.current.startIndex).toBe(0);
    expect(result.current.endIndex).toBe(9);
    expect(result.current.bottomSpacerHeight).toBe((1_000 - 9) * 100);

    act(() => {
      result.current.scrollToIndex(500);
    });

    expect(result.current.startIndex).toBeGreaterThan(490);
    expect(result.current.endIndex).toBeLessThanOrEqual(510);
    expect(result.current.topSpacerHeight).toBe(result.current.startIndex * 100);
  });

  it('clamps scroll range when itemCount shrinks and re-attaches when active toggles', () => {
    const container1 = document.createElement('div');
    Object.defineProperty(container1, 'clientHeight', { value: 500, configurable: true });
    const ref: { current: HTMLElement | null } = { current: container1 };

    const { result, rerender } = renderHook(
      ({ count, active }: { count: number; active: boolean }) =>
        useVirtualList({
          itemCount: count,
          estimatedItemHeight: 100,
          containerRef: ref,
          active,
          overscan: 2,
          virtualizeThreshold: 60,
        }),
      { initialProps: { count: 300, active: true } },
    );

    // Scroll to bottom of 300 items, then shrink to 100 items (still virtualized)
    act(() => {
      result.current.scrollToIndex(299);
    });
    expect(result.current.endIndex).toBe(300);

    rerender({ count: 100, active: true });
    expect(result.current.startIndex).toBeLessThan(result.current.endIndex);
    expect(result.current.endIndex).toBe(100);

    // Simulate unmounting & remounting a fresh scroll container via active toggle
    ref.current = null;
    rerender({ count: 100, active: false });
    const container2 = document.createElement('div');
    Object.defineProperty(container2, 'clientHeight', { value: 500, configurable: true });
    ref.current = container2;
    rerender({ count: 100, active: true });

    expect(result.current.startIndex).toBe(0);
    expect(result.current.topSpacerHeight).toBe(0);
  });
});
