import React, { useEffect, useRef } from "react";
import type { Telemetry } from "../types";

/** The quietest level the meter shows, in dB. */
const FLOOR_DB = -54;

const toDb = (level: number) => (level > 1e-5 ? 20 * Math.log10(level) : -100);

export type LevelAdvice = "silent" | "quiet" | "good" | "loud";

interface LevelMeterProps {
  telemetryRef: React.MutableRefObject<Telemetry>;
  /** Tells what to do about the level, in words. */
  onAdvice?: (advice: LevelAdvice) => void;
}

/** The microphone's level: a bar with a mark that holds the loudest moment, red once it clips. */
export const LevelMeter: React.FC<LevelMeterProps> = ({ telemetryRef, onAdvice }) => {
  const bar = useRef<HTMLDivElement>(null);
  const mark = useRef<HTMLDivElement>(null);
  const adviceRef = useRef(onAdvice);
  adviceRef.current = onAdvice;

  useEffect(() => {
    let raf = 0;
    let shown = FLOOR_DB;
    let held = FLOOR_DB;
    let heldAt = 0;
    let advice = "";
    let heardAt = performance.now();
    const tick = (now: number) => {
      const level = telemetryRef.current.input_level ?? 0;
      const db = toDb(level);
      shown = Math.max(db, shown - 1.1, FLOOR_DB);
      if (db >= held || now - heldAt > 2500) {
        held = Math.max(db, FLOOR_DB);
        heldAt = now;
      }
      const pct = (v: number) => `${(Math.min(1, 1 - v / FLOOR_DB) * 100).toFixed(1)}%`;
      if (bar.current) bar.current.style.clipPath = `inset(0 calc(100% - ${pct(shown)}) 0 0)`;
      if (mark.current) {
        mark.current.style.left = pct(held);
        mark.current.classList.toggle("over", held > -0.3);
      }
      // Even a quiet room has some noise. None at all means a virtual or muted microphone.
      if (level > 2e-5) heardAt = now;
      const next = now - heardAt > 2000 ? "silent" : held > -1 ? "loud" : held < -30 ? "quiet" : "good";
      if (next !== advice) {
        advice = next;
        adviceRef.current?.(next);
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [telemetryRef]);

  return (
    <div className="rec-meter" title="Microphone level">
      <div className="rec-meter-bar" ref={bar} />
      <div className="rec-meter-mark" ref={mark} />
    </div>
  );
};
