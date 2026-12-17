import React, { useEffect, useRef, useState } from "react";
import { RotateCcw } from "lucide-react";
import { dawBridge } from "../bridge";
import type { Telemetry } from "../types";

/**
 * Master meters: loudness in LUFS (momentary, short-term, integrated, with a short history) and a
 * live spectrum analyzer. Reads the engine's telemetry; nothing here changes the sound.
 */

const FLOOR = -70;
const HISTORY = 240; // samples at ~8 per second = 30 s
const TARGETS = [
  { label: "−14 streaming", value: -14 },
  { label: "−16 podcast", value: -16 },
  { label: "−23 EBU R128", value: -23 },
];
const FREQ_MARKS: [string, number][] = [
  ["50", 50],
  ["100", 100],
  ["200", 200],
  ["500", 500],
  ["1k", 1000],
  ["2k", 2000],
  ["5k", 5000],
  ["10k", 10000],
];

const fmt = (v: number | undefined) => (v === undefined || v <= FLOOR ? "−∞" : v.toFixed(1).replace("-", "−"));
const dbOf = (v: number) => (v > 1e-5 ? 20 * Math.log10(v) : -120);

interface Props {
  telemetryRef: React.MutableRefObject<Telemetry>;
}

export const MetersView: React.FC<Props> = ({ telemetryRef }) => {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [reading, setReading] = useState({ m: -120, s: -120, i: -120, pl: 0, pr: 0 });
  const [target, setTarget] = useState(TARGETS[0].value);
  const targetRef = useRef(target);
  targetRef.current = target;
  const history = useRef<number[]>([]);
  const hold = useRef<number[]>([]);

  // The analyzer follows the master bus while this window is open.
  useEffect(() => {
    void dawBridge.setSpectrumBus(0);
  }, []);

  // Numbers: 8 times a second is plenty to read.
  useEffect(() => {
    const id = window.setInterval(() => {
      const t = telemetryRef.current;
      setReading({
        m: t.lufs_momentary ?? -120,
        s: t.lufs_short_term ?? -120,
        i: t.lufs_integrated ?? -120,
        pl: dbOf(t.peak_left),
        pr: dbOf(t.peak_right),
      });
      history.current.push(t.lufs_momentary ?? -120);
      if (history.current.length > HISTORY) history.current.shift();
    }, 125);
    return () => window.clearInterval(id);
  }, [telemetryRef]);

  // Canvas: spectrum bars with peak hold, and the loudness history underneath.
  useEffect(() => {
    let raf = 0;
    const draw = () => {
      raf = requestAnimationFrame(draw);
      const canvas = canvasRef.current;
      if (!canvas) return;
      const dpr = window.devicePixelRatio || 1;
      const w = canvas.clientWidth;
      const h = canvas.clientHeight;
      if (w === 0 || h === 0) return;
      if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
        canvas.width = Math.round(w * dpr);
        canvas.height = Math.round(h * dpr);
      }
      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);

      const styles = getComputedStyle(canvas);
      const accent = styles.getPropertyValue("--accent").trim() || "#9a8cec";
      const grid = "rgba(255,255,255,0.07)";
      const label = "#686868";
      ctx.font = "9px Inter, sans-serif";

      const split = Math.round(h * 0.64);
      const left = 26;
      const right = w - 6;
      const specW = right - left;

      // Spectrum: log-spaced bins, 20 Hz to 20 kHz.
      const spec = telemetryRef.current.spectrum ?? [];
      ctx.strokeStyle = grid;
      ctx.fillStyle = label;
      ctx.lineWidth = 1;
      for (const db of [0, -24, -48]) {
        const y = 4 + (split - 22) * (-db / 72);
        ctx.beginPath();
        ctx.moveTo(left, y + 0.5);
        ctx.lineTo(right, y + 0.5);
        ctx.stroke();
        ctx.fillText(String(db), 2, y + 3);
      }
      for (const [text, hz] of FREQ_MARKS) {
        const x = left + (Math.log(hz / 20) / Math.log(1000)) * specW;
        ctx.beginPath();
        ctx.moveTo(x + 0.5, 4);
        ctx.lineTo(x + 0.5, split - 18);
        ctx.stroke();
        ctx.fillText(text, x - 6, split - 7);
      }
      if (hold.current.length !== spec.length) hold.current = spec.map(() => 0);
      const bw = specW / Math.max(1, spec.length);
      const top = 4;
      const bottom = split - 18;
      spec.forEach((v, i) => {
        const x = left + i * bw;
        const barH = Math.max(0, Math.min(1, v)) * (bottom - top);
        ctx.fillStyle = accent;
        ctx.globalAlpha = 0.55;
        ctx.fillRect(x + 0.5, bottom - barH, Math.max(1, bw - 1), barH);
        ctx.globalAlpha = 1;
        hold.current[i] = Math.max(v, hold.current[i] - 0.006);
        const hy = bottom - Math.min(1, hold.current[i]) * (bottom - top);
        ctx.fillStyle = "#c7c7c7";
        ctx.fillRect(x + 0.5, hy, Math.max(1, bw - 1), 1);
      });

      // Loudness history, newest on the right, with the chosen target as a dashed line.
      const gTop = split + 4;
      const gBottom = h - 4;
      const lo = -40;
      const hi = 0;
      const yOf = (l: number) => gBottom - ((Math.max(lo, Math.min(hi, l)) - lo) / (hi - lo)) * (gBottom - gTop);
      ctx.strokeStyle = grid;
      ctx.strokeRect(left + 0.5, gTop + 0.5, specW, gBottom - gTop);
      ctx.fillStyle = label;
      ctx.fillText("LUFS", 2, gTop + 8);
      ctx.setLineDash([3, 3]);
      ctx.strokeStyle = "rgba(255,255,255,0.35)";
      ctx.beginPath();
      ctx.moveTo(left, yOf(targetRef.current));
      ctx.lineTo(right, yOf(targetRef.current));
      ctx.stroke();
      ctx.setLineDash([]);
      const hist = history.current;
      if (hist.length > 1) {
        ctx.strokeStyle = "#d3d3d3";
        ctx.lineWidth = 1.25;
        ctx.beginPath();
        hist.forEach((l, i) => {
          const x = right - (hist.length - 1 - i) * (specW / HISTORY);
          const y = yOf(l <= FLOOR ? lo : l);
          if (i === 0) ctx.moveTo(x, y);
          else ctx.lineTo(x, y);
        });
        ctx.stroke();
        ctx.lineWidth = 1;
      }
    };
    raf = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(raf);
  }, [telemetryRef]);

  const delta = reading.i > FLOOR ? reading.i - target : null;

  return (
    <div className="meters">
      <div className="meters-readouts">
        <div className="meters-read">
          <span className="meters-lbl">Momentary</span>
          <span className="meters-val">{fmt(reading.m)}</span>
        </div>
        <div className="meters-read">
          <span className="meters-lbl">Short-term</span>
          <span className="meters-val">{fmt(reading.s)}</span>
        </div>
        <div className="meters-read main">
          <span className="meters-lbl">Integrated</span>
          <span className="meters-val">{fmt(reading.i)}</span>
          <span className="meters-sub">{delta === null ? "LUFS" : `${delta >= 0 ? "+" : "−"}${Math.abs(delta).toFixed(1)} LU vs target`}</span>
        </div>
        <div className="meters-read">
          <span className="meters-lbl">Peak L / R</span>
          <span className="meters-val small">
            {fmt(reading.pl)} / {fmt(reading.pr)}
          </span>
          <span className="meters-sub">dBFS</span>
        </div>
        <div className="meters-actions">
          <select className="meters-target" value={target} onChange={(e) => setTarget(Number(e.target.value))} title="Target loudness for the dashed line">
            {TARGETS.map((t) => (
              <option key={t.value} value={t.value}>
                {t.label}
              </option>
            ))}
          </select>
          <button className="meters-reset" onClick={() => void dawBridge.resetLoudness()} title="Start the integrated reading over">
            <RotateCcw size={12} /> Reset
          </button>
        </div>
      </div>
      <canvas ref={canvasRef} className="meters-canvas" />
    </div>
  );
};
