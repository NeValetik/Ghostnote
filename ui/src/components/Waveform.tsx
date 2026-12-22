import React, { useEffect, useRef, useState } from "react";
import { getSamplePeaks, getSynthPeaks, type WavePeaks } from "../bridge";
import { accent } from "../settings/accent";
import { useSetting } from "../settings/settings";

/** What a waveform is drawn from: a file on disk or a built-in preview voice. */
export type WaveSource =
  | { kind: "file"; path: string }
  | { kind: "synth"; name: string; midi: number };

export const waveSourceKey = (s: WaveSource) =>
  s.kind === "file" ? `file:${s.path}` : `synth:${s.name}:${s.midi}`;

const loadPeaks = (s: WaveSource) =>
  s.kind === "file" ? getSamplePeaks(s.path) : getSynthPeaks(s.name, s.midi);

/** Loads (cached) peaks for a source; `enabled` lets callers defer work until visible. */
export function usePeaks(source: WaveSource | null, enabled = true): WavePeaks | null {
  const [peaks, setPeaks] = useState<WavePeaks | null>(null);
  const key = source ? waveSourceKey(source) : "";

  useEffect(() => {
    setPeaks(null);
    if (!source || !enabled) return;
    let alive = true;
    loadPeaks(source)
      .then((p) => alive && setPeaks(p))
      .catch(() => alive && setPeaks(null));
    return () => {
      alive = false;
    };
    // `key` identifies the source; the object itself may be re-created each render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, enabled]);

  return peaks;
}

/**
 * Draws a mirrored min/max envelope.
 * `reveal` (0..1) limits how much is drawn; `playPos` (0..1, or <0 for none) splits
 * the played part into the brighter color and adds a cursor.
 */
export function drawPeaks(
  ctx: CanvasRenderingContext2D,
  w: number,
  h: number,
  peaks: WavePeaks,
  opts: {
    color: string;
    playedColor?: string;
    reveal?: number;
    playPos?: number;
    amp?: number;
    /** Stretch the audible part to the full width (drops the silent tail). */
    trimSilence?: boolean;
  }
) {
  const { color, playedColor = color, reveal = 1, playPos = -1, amp = 0.44, trimSilence = false } = opts;
  const mid = h / 2;
  let n = peaks.max.length;
  if (trimSilence) {
    let last = n - 1;
    while (last > 0 && peaks.max[last] - peaks.min[last] < 0.04) last--;
    n = Math.max(8, last + 1);
  }
  const upto = Math.floor(w * reveal);
  const playedX = playPos >= 0 ? playPos * w : -1;

  for (let x = 0; x < upto; x++) {
    const b = Math.min(n - 1, Math.floor((x / w) * n));
    const top = mid - peaks.max[b] * h * amp;
    const bottom = mid - peaks.min[b] * h * amp;
    const span = bottom - top;
    if (span < 0.6) continue; // leave silence empty instead of a flat line
    ctx.fillStyle = x < playedX ? playedColor : color;
    ctx.fillRect(x, top, 1, Math.max(1, span));
  }

  if (playedX >= 0) {
    ctx.fillStyle = "rgba(228,228,228,0.7)";
    ctx.fillRect(Math.floor(playedX), 2, 1, h - 4);
  }
}

/** Gets a canvas ready to draw on. Its picture stays in normal memory: from graphics memory it would be
 *  gone for good when the display driver restarts, as most of these are drawn only once. */
export function sizeCanvas(canvas: HTMLCanvasElement, w: number, h: number) {
  const dpr = window.devicePixelRatio || 1;
  const pw = Math.round(w * dpr);
  const ph = Math.round(h * dpr);
  if (canvas.width !== pw || canvas.height !== ph) {
    canvas.width = pw;
    canvas.height = ph;
  }
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  ctx?.setTransform(dpr, 0, 0, dpr, 0, 0);
  return ctx;
}

interface WaveThumbProps {
  source: WaveSource;
  width?: number;
  height?: number;
}

/** Tiny inline waveform for list rows. Loads only once scrolled into view. */
export const WaveThumb: React.FC<WaveThumbProps> = ({ source, width = 30, height = 14 }) => {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [visible, setVisible] = useState(false);
  const peaks = usePeaks(source, visible);
  const accentId = useSetting("appearance.accent");

  useEffect(() => {
    const el = canvasRef.current;
    if (!el || visible) return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setVisible(true);
          io.disconnect();
        }
      },
      { rootMargin: "120px" }
    );
    io.observe(el);
    return () => io.disconnect();
  }, [visible]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = sizeCanvas(canvas, width, height);
    if (!ctx) return;
    ctx.clearRect(0, 0, width, height);
    if (peaks) drawPeaks(ctx, width, height, peaks, { color: accent(), amp: 0.46, trimSilence: true });
  }, [peaks, width, height, accentId]);

  return (
    <canvas
      ref={canvasRef}
      className={`wave-thumb ${peaks ? "ready" : ""}`}
      style={{ width, height }}
    />
  );
};
