import React, { useCallback, useEffect, useRef, useState } from 'react';
import type { ScreenCapturePreview, ScreenRegion } from '../types/otp';

interface ScreenSnipOverlayProps {
  preview: ScreenCapturePreview;
  onCancel: () => void;
  onSelectRegion: (region: ScreenRegion) => Promise<void>;
}

interface Point {
  x: number;
  y: number;
}

export const ScreenSnipOverlay: React.FC<ScreenSnipOverlayProps> = ({
  preview,
  onCancel,
  onSelectRegion,
}) => {
  const imgRef = useRef<HTMLImageElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const [start, setStart] = useState<Point | null>(null);
  const [current, setCurrent] = useState<Point | null>(null);

  const finalizeSelection = useCallback(
    async (p1: Point, p2: Point) => {
      if (!imgRef.current || !stageRef.current) {
        return;
      }
      const imgRect = imgRef.current.getBoundingClientRect();
      const stageRect = stageRef.current.getBoundingClientRect();
      if (imgRect.width <= 0 || imgRect.height <= 0) {
        return;
      }

      const imgOffsetX = imgRect.left - stageRect.left;
      const imgOffsetY = imgRect.top - stageRect.top;

      // Clamp both drag corners inside the actual rendered image bounds before scaling
      const clampX = (v: number) => Math.max(0, Math.min(imgRect.width, v - imgOffsetX));
      const clampY = (v: number) => Math.max(0, Math.min(imgRect.height, v - imgOffsetY));

      const x1 = clampX(p1.x);
      const y1 = clampY(p1.y);
      const x2 = clampX(p2.x);
      const y2 = clampY(p2.y);

      const scaleX = preview.width / imgRect.width;
      const scaleY = preview.height / imgRect.height;

      const region: ScreenRegion = {
        x: Math.round(Math.min(x1, x2) * scaleX),
        y: Math.round(Math.min(y1, y2) * scaleY),
        width: Math.round(Math.abs(x2 - x1) * scaleX),
        height: Math.round(Math.abs(y2 - y1) * scaleY),
      };

      await onSelectRegion(region);
    },
    [onSelectRegion, preview.height, preview.width],
  );

  // Ensure mouseup outside `.snip-stage` also finishes selection instead of getting stuck
  useEffect(() => {
    if (!start) {
      return;
    }
    const onWindowMouseUp = () => {
      const p1 = start;
      const p2 = current ?? start;
      setStart(null);
      setCurrent(null);
      void finalizeSelection(p1, p2);
    };
    window.addEventListener('mouseup', onWindowMouseUp);
    return () => window.removeEventListener('mouseup', onWindowMouseUp);
  }, [start, current, finalizeSelection]);

  const handleMouseDown = (e: React.MouseEvent<HTMLDivElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const pt = { x: e.clientX - rect.left, y: e.clientY - rect.top };
    setStart(pt);
    setCurrent(pt);
  };

  const handleMouseMove = (e: React.MouseEvent<HTMLDivElement>) => {
    if (!start) {
      return;
    }
    const rect = e.currentTarget.getBoundingClientRect();
    setCurrent({ x: e.clientX - rect.left, y: e.clientY - rect.top });
  };

  const selectionStyle =
    start && current
      ? {
          left: Math.min(start.x, current.x),
          top: Math.min(start.y, current.y),
          width: Math.abs(current.x - start.x),
          height: Math.abs(current.y - start.y),
        }
      : null;

  return (
    <div className="snip-overlay" role="dialog" aria-modal="true" aria-label="框选屏幕二维码">
      <div className="snip-toolbar">
        <span>按住左键框选屏幕上的 2FA 二维码区域</span>
        <button type="button" className="btn btn-secondary" onClick={onCancel}>
          取消 (Esc)
        </button>
      </div>
      <div
        ref={stageRef}
        className="snip-stage"
        onMouseDown={handleMouseDown}
        onMouseMove={handleMouseMove}
      >
        <img
          ref={imgRef}
          src={`data:image/png;base64,${preview.png_base64}`}
          alt="屏幕预览"
          draggable={false}
        />
        {selectionStyle && <div className="snip-selection-rect" style={selectionStyle} />}
      </div>
    </div>
  );
};
