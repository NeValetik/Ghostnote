import React, { useEffect, useRef, useState } from "react";

interface FaderProps {
  value: number;
  min?: number;
  max?: number;
  defaultValue?: number;
  /** Fixed height in px; omit to fill the parent's height. */
  height?: number;
  accentCap?: boolean;
  disabled?: boolean;
  onChange: (value: number) => void;
  onHint?: (text: string) => void;
  label?: string;
}

const CAP_H = 10;

/**
 * Minimal vertical fader: slim rail, soft fill, small pill cap with a center line.
 */
export const Fader: React.FC<FaderProps> = ({
  value,
  min = 0,
  max = 1.25,
  defaultValue = 0.85,
  height,
  accentCap = false,
  disabled = false,
  onChange,
  onHint,
  label,
}) => {
  const trackRef = useRef<HTMLDivElement>(null);
  const [dragging, setDragging] = useState(false);
  const [measured, setMeasured] = useState(136);

  useEffect(() => {
    if (height !== undefined) return;
    const el = trackRef.current;
    if (!el) return;
    const ro = new ResizeObserver(([entry]) => setMeasured(entry.contentRect.height));
    ro.observe(el);
    return () => ro.disconnect();
  }, [height]);

  const h = height ?? measured;
  const norm = Math.min(1, Math.max(0, (value - min) / Math.max(1e-6, max - min)));
  const travel = Math.max(10, h - CAP_H);
  const topPx = (1 - norm) * travel;

  const updateFromClientY = (clientY: number) => {
    const el = trackRef.current;
    if (!el || disabled) return;
    const rect = el.getBoundingClientRect();
    const y = clientY - rect.top - CAP_H / 2;
    const nextNorm = 1 - Math.min(1, Math.max(0, y / travel));
    const nextVal = min + nextNorm * (max - min);
    onChange(nextVal);
    if (onHint && label) {
      onHint(`${label}: ${Math.round(nextVal * 100)}%`);
    }
  };

  return (
    <div
      ref={trackRef}
      className={`fader ${disabled ? "disabled" : ""} ${dragging ? "dragging" : ""}`}
      style={{ height: height ?? "100%" }}
      onPointerDown={(e) => {
        if (disabled || e.button !== 0) return;
        e.preventDefault();
        e.stopPropagation();
        e.currentTarget.setPointerCapture(e.pointerId);
        setDragging(true);
        updateFromClientY(e.clientY);
      }}
      onPointerMove={(e) => {
        if (!dragging) return;
        updateFromClientY(e.clientY);
      }}
      onPointerUp={() => setDragging(false)}
      onPointerCancel={() => setDragging(false)}
      onDoubleClick={(e) => {
        e.stopPropagation();
        if (!disabled) onChange(defaultValue);
      }}
      onWheel={(e) => {
        if (disabled) return;
        e.stopPropagation();
        const step = (max - min) / 40;
        onChange(Math.min(max, Math.max(min, value + (e.deltaY < 0 ? step : -step))));
      }}
    >
      <div className="fader-groove">
        <div
          className={`fader-fill ${accentCap ? "accent" : ""}`}
          style={{ height: `${(norm * 100).toFixed(1)}%` }}
        />
      </div>
      <div className={`fader-cap ${accentCap ? "accent" : ""}`} style={{ top: `${topPx.toFixed(1)}px` }} />
    </div>
  );
};
