import { useCallback, useEffect, useState, type RefObject } from 'react';

export interface VirtualListOptions {
  itemCount: number;
  estimatedItemHeight: number;
  containerRef: RefObject<HTMLElement | null>;
  /** Set to false while the scroll container is unmounted or hidden so listeners re-attach on remount. */
  active?: boolean;
  overscan?: number;
  /** Below this threshold, render all items directly without virtualization overhead. */
  virtualizeThreshold?: number;
  fallbackViewportHeight?: number;
}

export interface VirtualListResult {
  virtualized: boolean;
  startIndex: number;
  endIndex: number;
  topSpacerHeight: number;
  bottomSpacerHeight: number;
  scrollToIndex: (index: number) => void;
}

/**
 * Lightweight zero-dependency list virtualizer using top/bottom spacers.
 * Keeps DOM node count O(visible) for 1,000–10,000+ accounts while preserving
 * natural document flow, drag-and-drop, and keyboard navigation.
 */
export function useVirtualList({
  itemCount,
  estimatedItemHeight,
  containerRef,
  active = true,
  overscan = 6,
  virtualizeThreshold = 60,
  fallbackViewportHeight = 600,
}: VirtualListOptions): VirtualListResult {
  const virtualized = active && itemCount > virtualizeThreshold;
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(fallbackViewportHeight);

  // Re-attach scroll & resize listeners whenever virtualization activates or the container remounts (`active` toggles)
  useEffect(() => {
    if (!virtualized) {
      setScrollTop(0);
      return;
    }
    const el = containerRef.current;
    if (!el) {
      return;
    }

    const updateMetrics = () => {
      setScrollTop(el.scrollTop);
      if (el.clientHeight > 0) {
        setViewportHeight(el.clientHeight);
      }
    };

    updateMetrics();

    let rafId: number | null = null;
    const onScroll = () => {
      if (rafId !== null) {
        return;
      }
      rafId = window.requestAnimationFrame(() => {
        rafId = null;
        setScrollTop(el.scrollTop);
      });
    };

    el.addEventListener('scroll', onScroll, { passive: true });

    let resizeObserver: ResizeObserver | null = null;
    if (typeof ResizeObserver !== 'undefined') {
      resizeObserver = new ResizeObserver(() => {
        if (el.clientHeight > 0) {
          setViewportHeight(el.clientHeight);
        }
      });
      resizeObserver.observe(el);
    }

    return () => {
      el.removeEventListener('scroll', onScroll);
      if (rafId !== null) {
        window.cancelAnimationFrame(rafId);
      }
      resizeObserver?.disconnect();
    };
  }, [virtualized, active, containerRef]);

  const effectiveViewport = Math.max(estimatedItemHeight, viewportHeight);
  const maxScrollTop = Math.max(0, itemCount * estimatedItemHeight - effectiveViewport);
  const clampedScrollTop = Math.min(scrollTop, maxScrollTop);

  // Keep DOM scrollTop synchronized when itemCount shrinks (e.g. search filtering while scrolled down)
  useEffect(() => {
    if (!virtualized) {
      return;
    }
    if (scrollTop > maxScrollTop) {
      setScrollTop(maxScrollTop);
      const el = containerRef.current;
      if (el && el.scrollTop > maxScrollTop) {
        el.scrollTop = maxScrollTop;
      }
    }
  }, [virtualized, scrollTop, maxScrollTop, containerRef]);

  const scrollToIndex = useCallback(
    (index: number) => {
      const el = containerRef.current;
      if (!el || itemCount === 0) {
        return;
      }
      const clamped = Math.max(0, Math.min(index, itemCount - 1));
      const itemTop = clamped * estimatedItemHeight;
      const itemBottom = itemTop + estimatedItemHeight;
      const currentHeight = el.clientHeight > 0 ? el.clientHeight : viewportHeight;
      if (itemTop < el.scrollTop) {
        el.scrollTop = itemTop;
        setScrollTop(itemTop);
      } else if (itemBottom > el.scrollTop + currentHeight) {
        const nextTop = Math.max(0, itemBottom - currentHeight);
        el.scrollTop = nextTop;
        setScrollTop(nextTop);
      }
    },
    [containerRef, estimatedItemHeight, itemCount, viewportHeight],
  );

  if (!virtualized) {
    return {
      virtualized: false,
      startIndex: 0,
      endIndex: itemCount,
      topSpacerHeight: 0,
      bottomSpacerHeight: 0,
      scrollToIndex,
    };
  }

  const startIndex = Math.max(0, Math.floor(clampedScrollTop / estimatedItemHeight) - overscan);
  const visibleCount = Math.ceil(effectiveViewport / estimatedItemHeight) + overscan * 2;
  const endIndex = Math.min(itemCount, startIndex + visibleCount);

  return {
    virtualized: true,
    startIndex,
    endIndex,
    topSpacerHeight: startIndex * estimatedItemHeight,
    bottomSpacerHeight: Math.max(0, (itemCount - endIndex) * estimatedItemHeight),
    scrollToIndex,
  };
}
