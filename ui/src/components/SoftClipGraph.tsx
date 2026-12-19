import React, { useRef } from "react";
import { SOFT_CLIP_ID, dbToGain, softClipCurve, softClipKneeStart } from "../softClip";

export { SOFT_CLIP_ID };

interface SoftClipGraphProps {
  drive: number; // dB
  ceiling: number; // dB
  knee: number; // %
  onChange: (paramId: 1 | 2, value: number) => void;
  onHint: (text: string) => void;
}

const W = 196;
const H = 124;
const PAD = 8;
const X_MAX = 1.5; // input level shown, linear (before drive)
const Y_MAX = 1.1; // output level shown, linear

/**
 * The effect's transfer curve: input level across, output level up. The dashed line is "no
 * change"; the curve leaves it at the knee and levels off at the ceiling. Drag the round handle
 * up and down to set the ceiling, the diamond sideways to move the knee.
 */
export const SoftClipGraph: React.FC<SoftClipGraphProps> = ({ drive, ceiling, knee, onChange, onHint }) => {
  const svgRef = useRef<SVGSVGElement>(null);
  const driveG = dbToGain(drive);
  const ceilG = dbToGain(ceiling);
  const kneeN = knee / 100;
  const tStart = softClipKneeStart(ceilG, kneeN);

  const px = (xIn: number) => PAD + (xIn / X_MAX) * (W - PAD * 2);
  const py = (yOut: number) => H - PAD - (yOut / Y_MAX) * (H - PAD * 2);

  const points: string[] = [];
  for (let i = 0; i <= 120; i++) {
    const xIn = (i / 120) * X_MAX;
    points.push(`${px(xIn).toFixed(1)},${py(softClipCurve(xIn * driveG, ceilG, kneeN)).toFixed(1)}`);
  }

  const fromEvent = (e: React.PointerEvent) => {
    const r = svgRef.current!.getBoundingClientRect();
    const sx = ((e.clientX - r.left) / r.width) * W;
    const sy = ((e.clientY - r.top) / r.height) * H;
    return {
      xIn: ((sx - PAD) / (W - PAD * 2)) * X_MAX,
      yOut: ((H - PAD - sy) / (H - PAD * 2)) * Y_MAX,
    };
  };

  const startDrag = (kind: "ceiling" | "knee") => (e: React.PointerEvent) => {
    e.preventDefault();
    const el = e.currentTarget as Element;
    el.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => {
      const { xIn, yOut } = fromEvent(ev as unknown as React.PointerEvent);
      if (kind === "ceiling") {
        const db = Math.max(-12, Math.min(0, 20 * Math.log10(Math.max(yOut, 1e-4))));
        onChange(1, Math.round(db * 10) / 10);
        onHint(`Ceiling ${db.toFixed(1)} dB`);
      } else {
        // The knee handle sits at the input level where the curve starts to bend.
        const t = Math.max(0.05 * ceilG, Math.min(ceilG, xIn * driveG));
        const k = Math.max(0, Math.min(100, ((1 - t / ceilG) / 0.95) * 100));
        onChange(2, Math.round(k));
        onHint(`Knee ${Math.round(k)}%`);
      }
    };
    const up = () => {
      el.removeEventListener("pointermove", move as EventListener);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
    };
    el.addEventListener("pointermove", move as EventListener);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  };

  const kneeX = px(tStart / driveG);
  const kneeY = py(tStart);
  // Ceiling handle: out on the flat part of the curve, a couple of knee-widths past where it bends.
  const ceilX = px(Math.min(X_MAX * 0.94, (tStart + 2.5 * Math.max(ceilG - tStart, 0.05 * ceilG)) / driveG));
  const ceilY = py(ceilG);

  return (
    <svg
      ref={svgRef}
      className="softclip-graph"
      viewBox={`0 0 ${W} ${H}`}
      width="100%"
      aria-label="Soft clip transfer curve"
    >
      <rect x={0} y={0} width={W} height={H} rx={4} className="sc-bg" />
      {[0.25, 0.5, 0.75, 1].map((v) => (
        <line key={v} x1={PAD} x2={W - PAD} y1={py(v)} y2={py(v)} className="sc-grid" />
      ))}
      {[0.5, 1, 1.5].map((v) => (
        <line key={v} y1={PAD} y2={H - PAD} x1={px(v)} x2={px(v)} className="sc-grid" />
      ))}
      <line x1={px(0)} y1={py(0)} x2={px(Y_MAX)} y2={py(Y_MAX)} className="sc-ref" />
      <line x1={PAD} x2={W - PAD} y1={ceilY} y2={ceilY} className="sc-ceiling" />
      <polyline points={points.join(" ")} className="sc-curve" fill="none" />
      <g className="sc-handle" onPointerDown={startDrag("ceiling")}>
        <circle cx={ceilX} cy={ceilY} r={9} className="sc-hit" />
        <circle cx={ceilX} cy={ceilY} r={4} />
      </g>
      <g className="sc-handle" onPointerDown={startDrag("knee")}>
        <circle cx={kneeX} cy={kneeY} r={9} className="sc-hit" />
        <rect x={kneeX - 3.5} y={kneeY - 3.5} width={7} height={7} transform={`rotate(45 ${kneeX} ${kneeY})`} />
      </g>
    </svg>
  );
};
