import React, { useRef } from "react";
import type { AutomationTarget } from "../types";
import { useAutomationMenu } from "../automationMenu";

interface KnobProps {
  value: number;
  min: number;
  max: number;
  defaultValue?: number;
  size?: number;
  bipolar?: boolean;
  /** Arc color; any CSS color, including var(--accent). */
  accent?: string;
  label?: string;
  valueText?: string;
  onChange: (value: number) => void;
  onHint?: (text: string) => void;
  /** What right-click "Create automation clip" will move. */
  automation?: AutomationTarget;
}

/** Neutral arc color for secondary knobs (pan, swing). */
export const KNOB_NEUTRAL = "#8e8e8e";

/**
 * Minimal rotary: thin arc track, soft disc, pointer. Hover states are CSS-driven.
 */
export const Knob: React.FC<KnobProps> = ({
  value,
  min,
  max,
  defaultValue,
  size = 24,
  bipolar = false,
  accent = "var(--accent)",
  label,
  valueText,
  onChange,
  onHint,
  automation,
}) => {
  const menu = useAutomationMenu();
  const dragRef = useRef<{ startY: number; startVal: number } | null>(null);
  const norm = Math.min(1, Math.max(0, (value - min) / Math.max(1e-6, max - min)));

  const startAngle = -135;
  const endAngle = 135;
  const angle = startAngle + norm * (endAngle - startAngle);
  const centerAngle = bipolar ? 0 : startAngle;

  const cx = size / 2;
  const cy = size / 2;
  const arcR = size * 0.43;
  const capR = size * 0.29;
  const stroke = size >= 30 ? 2 : 1.7;

  const polar = (deg: number, radius: number) => {
    const rad = ((deg - 90) * Math.PI) / 180;
    return { x: cx + radius * Math.cos(rad), y: cy + radius * Math.sin(rad) };
  };

  const arcPath = (a1: number, a2: number) => {
    const from = Math.min(a1, a2);
    const to = Math.max(a1, a2);
    if (to - from < 1.5) return "";
    const p1 = polar(from, arcR);
    const p2 = polar(to, arcR);
    const largeArc = to - from > 180 ? 1 : 0;
    return `M ${p1.x.toFixed(2)} ${p1.y.toFixed(2)} A ${arcR.toFixed(2)} ${arcR.toFixed(2)} 0 ${largeArc} 1 ${p2.x.toFixed(2)} ${p2.y.toFixed(2)}`;
  };

  const ptrStart = polar(angle, capR * 0.3);
  const ptrEnd = polar(angle, capR * 0.85);

  return (
    <div
      className="knob-wrap"
      onContextMenu={automation ? (e) => menu.open(e, automation) : undefined}
      onMouseEnter={() => onHint?.(label ? `${label}: ${valueText ?? value.toFixed(1)}` : "")}
      onMouseLeave={() => onHint?.("")}
    >
      <svg
        width={size}
        height={size}
        className="knob-svg"
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          e.preventDefault();
          e.stopPropagation();
          e.currentTarget.setPointerCapture(e.pointerId);
          dragRef.current = { startY: e.clientY, startVal: value };
        }}
        onPointerMove={(e) => {
          if (!dragRef.current) return;
          const dy = dragRef.current.startY - e.clientY;
          const fine = e.shiftKey ? 0.25 : 1.0;
          const next = Math.min(
            max,
            Math.max(min, dragRef.current.startVal + (dy / 130) * (max - min) * fine)
          );
          onChange(next);
          if (onHint && label) onHint(`${label}: ${valueText ?? next.toFixed(1)}`);
        }}
        onPointerUp={() => {
          dragRef.current = null;
        }}
        onDoubleClick={(e) => {
          e.stopPropagation();
          if (defaultValue !== undefined) onChange(defaultValue);
        }}
        onWheel={(e) => {
          e.stopPropagation();
          const step = ((max - min) / 60) * (e.shiftKey ? 0.25 : 1);
          onChange(Math.min(max, Math.max(min, value + (e.deltaY < 0 ? step : -step))));
        }}
      >
        <path
          className="knob-track"
          d={arcPath(startAngle, endAngle)}
          fill="none"
          strokeWidth={stroke}
          strokeLinecap="round"
        />
        <path
          d={arcPath(centerAngle, angle)}
          fill="none"
          style={{ stroke: accent }}
          strokeWidth={stroke}
          strokeLinecap="round"
        />
        <circle className="knob-cap" cx={cx} cy={cy} r={capR} strokeWidth={0.8} />
        <line
          className="knob-ptr"
          x1={ptrStart.x}
          y1={ptrStart.y}
          x2={ptrEnd.x}
          y2={ptrEnd.y}
          strokeWidth={1.4}
          strokeLinecap="round"
        />
      </svg>
      {label && <span className="knob-label">{label}</span>}
      {valueText && <span className="knob-value">{valueText}</span>}
    </div>
  );
};
