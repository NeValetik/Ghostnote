import React, { useEffect, useRef } from "react";
import { Play, RotateCcw, Square, Trash2, X } from "lucide-react";
import type { SongGrid, SongTime } from "../tempo/songTime";
import type { Telemetry } from "../types";
import { LEVELS_PER_STEP, type Recorder } from "../recorder";
import { LevelMeter } from "./LevelMeter";
import { sizeCanvas } from "./Waveform";
import "./recording.css";

interface LiveClipProps {
  recorder: Recorder;
  telemetryRef: React.MutableRefObject<Telemetry>;
  barPx: number;
  grid: SongGrid;
  /** The visible part of the lane, in pixels from its start. */
  view: () => { left: number; width: number };
}

/** The take being recorded, growing on its track with the playhead. */
export const LiveClip: React.FC<LiveClipProps> = ({ recorder, telemetryRef, barPx, grid, view }) => {
  const box = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const { live, phase, settings } = recorder;

  useEffect(() => {
    let raf = 0;
    const stepPx = barPx / 16;
    const tick = () => {
      const el = box.current;
      const cv = canvas.current;
      const { startStep, levels } = live.current;
      if (el && cv) {
        const t = telemetryRef.current;
        // While the take is being placed it stays as long as it got.
        const steps = t.record === "recording" ? Math.max(0, t.playhead_step - startStep) : levels.length / LEVELS_PER_STEP;
        const left = startStep * stepPx;
        const width = Math.max(2, steps * stepPx);
        el.style.left = `${left}px`;
        el.style.width = `${width}px`;
        // Only what can be seen is drawn, however long the take gets.
        const v = view();
        const from = Math.max(0, v.left - left);
        const to = Math.min(width, v.left + v.width - left);
        const w = Math.max(1, Math.ceil(to - from));
        const h = el.clientHeight;
        cv.style.left = `${from}px`;
        const ctx = sizeCanvas(cv, w, h);
        if (ctx) {
          ctx.clearRect(0, 0, w, h);
          ctx.fillStyle = "rgba(226, 138, 130, 0.85)";
          const px = stepPx / LEVELS_PER_STEP;
          const first = Math.floor(from / px);
          const last = Math.min(levels.length, Math.ceil(to / px));
          for (let i = first; i < last; i++) {
            const a = Math.max(0.6, Math.min(1, levels[i]) * h * 0.48);
            ctx.fillRect(i * px - from, h / 2 - a, Math.max(1, px - 0.35), a * 2);
          }
        }
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [barPx, live, telemetryRef, view]);

  return (
    <>
      {settings.loopBars !== null && (
        <div className="rec-loop" style={{ left: (live.current.startStep / 16) * barPx, width: settings.loopBars * grid.part(live.current.startStep / 16).len * barPx }} />
      )}
      <div className={`rec-live ${phase}`} ref={box}>
        <canvas ref={canvas} />
      </div>
    </>
  );
};

const clock = (seconds: number) => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;

interface RecordBarProps {
  recorder: Recorder;
  telemetryRef: React.MutableRefObject<Telemetry>;
  time: SongTime;
  onListen: (step: number) => void;
  /** Which of the take's passes is heard, by clip id. */
  heard: number | null;
  onChoose: (clipId: number) => void;
}

/** Floats over the playlist: the count-in, the running take, and afterwards what to do with it. */
export const RecordBar: React.FC<RecordBarProps> = ({ recorder, telemetryRef, time, onListen, heard, onChoose }) => {
  const { phase, last, track } = recorder;
  const text = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    if (phase !== "count_in" && phase !== "recording") return;
    const began = performance.now();
    let raf = 0;
    const tick = () => {
      const t = telemetryRef.current;
      if (text.current) {
        text.current.textContent =
          phase === "count_in" ? String(Math.max(1, Math.ceil(t.count_in ?? 0))) : clock((performance.now() - began) / 1000);
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [phase, telemetryRef]);

  if (phase === "count_in") {
    return (
      <div className="rec-bar counting" key="count">
        <span className="rec-big" ref={text} />
        <span>Get ready · track {track + 1}</span>
        <LevelMeter telemetryRef={telemetryRef} />
      </div>
    );
  }
  if (phase === "recording" || phase === "starting" || phase === "saving") {
    return (
      <div className="rec-bar" key="run">
        <span className={`rec-dot ${phase}`} />
        {phase === "recording" ? (
          <>
            <span className="rec-time" ref={text} />
            <span>Track {track + 1}</span>
            <LevelMeter telemetryRef={telemetryRef} />
            <button className="rec-btn strong" onClick={recorder.stop}>
              <Square size={9} fill="currentColor" /> Stop
            </button>
          </>
        ) : (
          <span>{phase === "starting" ? "Opening the microphone…" : "Placing the take…"}</span>
        )}
      </div>
    );
  }
  if (!last) return null;
  const seconds = last.clips.reduce((m, c) => Math.max(m, time.secs(c.bar + c.length_bars) - time.secs(c.bar)), 0);
  // Earliest pass first, as they were sung.
  const passes = [...last.clips].reverse();
  return (
    <div className="rec-bar" key="done">
      <span className="rec-name">{last.name}</span>
      <span className="rec-dim">{clock(seconds)}</span>
      {passes.length > 1 && (
        <span className="seg rec-passes" title="Which pass is heard. All of them stay on the playlist.">
          {passes.map((c, i) => (
            <button key={c.id} className={c.id === heard ? "active" : ""} onClick={() => onChoose(c.id)}>
              {i + 1}
            </button>
          ))}
        </span>
      )}
      <button className="rec-btn" onClick={() => onListen(last.fromStep)} title="Play from where the take begins">
        <Play size={10} fill="currentColor" /> Listen
      </button>
      <button className="rec-btn" onClick={recorder.redo} title="Remove this take and record again from the same spot">
        <RotateCcw size={10} /> Again
      </button>
      <button className="rec-btn" onClick={recorder.discard} title="Take it off the playlist. The sound file is kept.">
        <Trash2 size={10} /> Discard
      </button>
      <button className="rec-x" onClick={recorder.dismiss} title="Keep it and close" aria-label="Keep it and close">
        <X size={11} />
      </button>
    </div>
  );
};
