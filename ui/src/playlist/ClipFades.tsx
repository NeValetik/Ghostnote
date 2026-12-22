import React from "react";
import type { FadeSide } from "./fades";
import "./fades.css";

const POINTS = 16;

/** Shades what a fade takes away, along the curve the engine uses. */
const Shade: React.FC<{ side: FadeSide; width: number }> = ({ side, width }) => {
  if (width < 1) return null;
  const curve = Array.from({ length: POINTS + 1 }, (_, i) => {
    const t = i / POINTS;
    return [side === "in" ? t : 1 - t, 1 - Math.sin((t * Math.PI) / 2)] as const;
  });
  const line = curve.map(([x, y]) => `${x},${y}`).join(" ");
  return (
    <svg className={`clip-fade ${side}`} style={{ width }} viewBox="0 0 1 1" preserveAspectRatio="none" aria-hidden="true">
      <polygon points={`${line} ${side === "in" ? "1,0 0,0" : "0,0 1,0"}`} />
      <polyline points={line} />
    </svg>
  );
};

interface Props {
  fadeIn: number;
  fadeOut: number;
  width: number;
  barPx: number;
  /** A handle was pressed; the playlist follows the pointer from here. */
  onGrab: (e: React.PointerEvent, side: FadeSide) => void;
  onReset: (side: FadeSide) => void;
}

/** The fades of a sound on the playlist, with a handle for each in the upper corners. */
export const ClipFades: React.FC<Props> = ({ fadeIn, fadeOut, width, barPx, onGrab, onReset }) => {
  const handle = (side: FadeSide, bars: number) => (
    <span
      className={`clip-fade-handle ${side} ${bars > 0 ? "set" : ""}`}
      // Clear of the edge, which crops.
      style={{ [side === "in" ? "left" : "right"]: Math.max(8, Math.min(width - 16, bars * barPx - 4)) }}
      title={`Drag to fade ${side} · double-click to remove`}
      onPointerDown={(e) => onGrab(e, side)}
      onDoubleClick={() => onReset(side)}
    />
  );
  return (
    <>
      <Shade side="in" width={fadeIn * barPx} />
      <Shade side="out" width={fadeOut * barPx} />
      {width >= 40 && handle("in", fadeIn)}
      {width >= 40 && handle("out", fadeOut)}
    </>
  );
};
