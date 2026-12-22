import React, { useEffect, useRef, useState } from "react";
import { dawBridge } from "../bridge";
import { drawPeaks, sizeCanvas, usePeaks } from "../components/Waveform";
import { DialogShell } from "../dialogs/DialogShell";
import { SAMPLER_PARAM as P, stretchRatio, type SampleStretch } from "../types";
import type { SampleDialogContext } from "./index";
import { accentHi } from "../settings/accent";
import { useSetting } from "../settings/settings";
import "./samples.css";

const DEFAULTS: Record<number, number> = { [P.end]: 100, [P.cutoff]: 20000 };
const WAVE_H = 120;
/** Start and end stay this far apart, in percent. */
const MIN_PART = 0.1;

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));
const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

// The ear hears frequency in ratios, so the slider moves in them too.
const cutoffToSlider = (hz: number) => (Math.log(hz / 40) / Math.log(500)) * 100;
const sliderToCutoff = (v: number) => (v >= 100 ? 20000 : Math.round(40 * 500 ** (v / 100)));

interface RowProps {
  field: string;
  label: string;
  children: React.ReactNode;
}

const Row: React.FC<RowProps> = ({ field, label, children }) => (
  <div className="smp-row" data-field={field}>
    <span className="smp-label">{label}</span>
    {children}
  </div>
);

interface SliderProps {
  field: string;
  label: string;
  value: number;
  max: number;
  step?: number;
  text: string;
  onChange: (v: number) => void;
}

const Slider: React.FC<SliderProps> = ({ field, label, value, max, step = 1, text, onChange }) => (
  <Row field={field} label={label}>
    <input type="range" aria-label={label} aria-valuetext={text} min={0} max={max} step={step} value={value} onChange={(e) => onChange(e.target.valueAsNumber)} />
    <span className="smp-value">{text}</span>
  </Row>
);

const Toggle: React.FC<{ field: string; label: string; on: boolean; onChange: (on: boolean) => void }> = ({ field, label, on, onChange }) => (
  <Row field={field} label={label}>
    <button role="switch" aria-checked={on} aria-label={label} className={`switch ${on ? "on" : ""}`} onClick={() => onChange(!on)}>
      <span />
    </button>
  </Row>
);

interface NumberProps {
  label: string;
  value: number;
  min: number;
  max: number;
  unit: string;
  disabled: boolean;
  onCommit: (v: number) => void;
}

const NumberBox: React.FC<NumberProps> = ({ label, value, min, max, unit, disabled, onCommit }) => (
  <span className="set-number">
    <input
      type="number"
      aria-label={label}
      key={value}
      defaultValue={Math.round(value * 100) / 100}
      min={min}
      max={max}
      step="any"
      disabled={disabled}
      onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
      onBlur={(e) => {
        const n = e.target.valueAsNumber;
        const clean = Number.isFinite(n) ? clamp(n, min, max) : value;
        e.target.value = String(Math.round(clean * 100) / 100);
        if (Math.abs(clean - value) > 0.005) onCommit(clean);
      }}
    />
    {unit}
  </span>
);

export const SampleEditor: React.FC<{ ctx: SampleDialogContext; channelId: number; onClose: () => void }> = ({ ctx, channelId, onClose }) => {
  const channel = ctx.project.channels.find((c) => c.id === channelId);
  const path = channel?.sample_path ?? null;
  const peaks = usePeaks(path ? { kind: "file", path } : null);
  const boxRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [width, setWidth] = useState(0);
  const [info, setInfo] = useState<{ duration: number; tempo: number | null } | null>(null);
  const [sensitivity, setSensitivity] = useState(0.5);
  const [cuts, setCuts] = useState<number[]>(channel?.slices ?? []);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const value = (id: number) => channel?.param_values.find(([p]) => p === id)?.[1] ?? DEFAULTS[id] ?? 0;
  const change = (id: number, v: number) => ctx.onChannelParam(channelId, id, v);
  const start = value(P.start);
  const end = value(P.end);
  const fadeIn = value(P.fadeIn);
  const fadeOut = value(P.fadeOut);
  const bpm = ctx.project.bpm;
  const ratio = channel ? stretchRatio(channel, bpm) : 1;
  const duration = info?.duration ?? 0;
  // The waveform below is drawn again on every render, so a new accent only has to cause one.
  useSetting("appearance.accent");

  useEffect(() => {
    let alive = true;
    dawBridge.sampleInfo(channelId).then(
      (i) => alive && setInfo(i),
      (e) => alive && setError(message(e)),
    );
    return () => {
      alive = false;
    };
  }, [channelId, path]);

  useEffect(() => {
    const box = boxRef.current;
    if (!box) return;
    const observer = new ResizeObserver(() => setWidth(box.clientWidth));
    observer.observe(box);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !peaks || width <= 0) return;
    const ctx2d = sizeCanvas(canvas, width, WAVE_H);
    if (!ctx2d) return;
    ctx2d.clearRect(0, 0, width, WAVE_H);
    drawPeaks(ctx2d, width, WAVE_H, peaks, { color: "#8f8f8f" });
    const [x0, x1] = [(start / 100) * width, (end / 100) * width];
    ctx2d.fillStyle = "rgba(0, 0, 0, 0.6)";
    ctx2d.fillRect(0, 0, x0, WAVE_H);
    ctx2d.fillRect(x1, 0, width - x1, WAVE_H);
    if (duration <= 0) return;
    // Fades are in played time, which stretching makes longer. Backwards, the fade-in is at the end.
    const px = (ms: number) => Math.min(x1 - x0, (ms / 1000 / (duration * ratio)) * width);
    const reverse = value(P.reverse) >= 0.5;
    const [left, right] = reverse ? [px(fadeOut), px(fadeIn)] : [px(fadeIn), px(fadeOut)];
    ctx2d.strokeStyle = accentHi(0.9);
    ctx2d.beginPath();
    if (left > 0) {
      ctx2d.moveTo(x0, WAVE_H);
      ctx2d.lineTo(x0 + left, 0);
    }
    if (right > 0) {
      ctx2d.moveTo(x1 - right, 0);
      ctx2d.lineTo(x1, WAVE_H);
    }
    ctx2d.stroke();
  });

  if (!channel || !path) {
    return (
      <DialogShell title="Sample editor" onClose={onClose}>
        This channel no longer plays a sample.
      </DialogShell>
    );
  }

  const setStart = (v: number) => change(P.start, clamp(v, 0, end - MIN_PART));
  const setEnd = (v: number) => change(P.end, clamp(v, start + MIN_PART, 100));

  const handle = (label: string, at: number, set: (v: number) => void) => (
    <div
      className="smp-handle"
      style={{ left: `${at}%` }}
      role="slider"
      tabIndex={0}
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(at * 10) / 10}
      onPointerDown={(e) => {
        e.preventDefault();
        e.currentTarget.focus();
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerMove={(e) => {
        const box = boxRef.current?.getBoundingClientRect();
        if (box && e.currentTarget.hasPointerCapture(e.pointerId)) set(((e.clientX - box.left) / box.width) * 100);
      }}
      onKeyDown={(e) => {
        const by = e.shiftKey ? 5 : 0.5;
        if (e.key === "ArrowLeft") set(at - by);
        if (e.key === "ArrowRight") set(at + by);
      }}
    />
  );

  const run = async (job: () => Promise<void>) => {
    setBusy(true);
    setError("");
    try {
      await job();
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(false);
    }
  };

  const stretch = channel.stretch ?? null;
  const setStretch = (next: SampleStretch | null) => run(async () => ctx.onProject(await dawBridge.setSampleStretch(channelId, next)));
  const settings: SampleStretch = stretch ?? { mode: "follow_tempo", source_bpm: info?.tempo ?? bpm, ratio: 1 };

  /** Adds a cut, or takes away the one that is there. */
  const toggleCut = (e: React.MouseEvent) => {
    const box = boxRef.current?.getBoundingClientRect();
    if (!box || duration <= 0) return;
    const at = ((e.clientX - box.left) / box.width) * duration;
    const near = (5 / box.width) * duration;
    const rest = cuts.filter((c) => Math.abs(c - at) > near);
    setCuts(rest.length < cuts.length ? rest : [...cuts, at].sort((a, b) => a - b));
  };

  const findHits = () => run(async () => setCuts(await dawBridge.detectSlices(channelId, sensitivity)));
  const slice = () =>
    run(async () => {
      const list = cuts.length ? cuts : await dawBridge.detectSlices(channelId, sensitivity);
      const done = await dawBridge.sliceToPattern(channelId, list);
      ctx.onProject(done.project);
      ctx.onSelectChannel(done.channel_id);
      ctx.setHint(`${list.length} slices written to the pattern`);
      onClose();
    });

  const sliced = (channel.slices?.length ?? 0) > 0;
  const percent = (v: number) => `${v.toFixed(1)}%`;
  const ms = (v: number) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${Math.round(v)} ms`);
  const cutoff = value(P.cutoff);

  return (
    <DialogShell
      title={`Sample: ${channel.name}`}
      width={640}
      className="smp"
      onClose={onClose}
      busy={busy}
      hint={error ? <span role="alert">{error}</span> : duration > 0 && `${(duration * ratio).toFixed(2)} s${ratio === 1 ? "" : `, ${duration.toFixed(2)} s in the file`}`}
      footer={
        <button className="gitreq-btn" onClick={() => ctx.onAudition(channelId)}>
          Play
        </button>
      }
    >
      <div className="smp-wave" ref={boxRef} style={{ height: WAVE_H }} onDoubleClick={toggleCut}>
        <canvas ref={canvasRef} aria-hidden />
        {duration > 0 && cuts.map((c) => <span key={c} className="smp-cut" style={{ left: `${(c / duration) * 100}%` }} />)}
        {handle("Start", start, setStart)}
        {handle("End", end, setEnd)}
      </div>

      <div className="smp-columns">
        <section>
          <h3>Part</h3>
          <Slider field="start" label="Start" value={start} max={100} step={0.1} text={percent(start)} onChange={setStart} />
          <Slider field="end" label="End" value={end} max={100} step={0.1} text={percent(end)} onChange={setEnd} />
          <Slider field="fadeIn" label="Fade in" value={fadeIn} max={10000} step={5} text={ms(fadeIn)} onChange={(v) => change(P.fadeIn, v)} />
          <Slider field="fadeOut" label="Fade out" value={fadeOut} max={10000} step={5} text={ms(fadeOut)} onChange={(v) => change(P.fadeOut, v)} />
          {sliced && <p className="smp-note">This sample is sliced: every slice plays its own part, so start and end have no effect.</p>}
        </section>
        <section>
          <h3>Playback</h3>
          <Toggle field="reverse" label="Reverse" on={value(P.reverse) >= 0.5} onChange={(on) => change(P.reverse, on ? 1 : 0)} />
          <Toggle field="loop" label="Loop while the note lasts" on={value(P.loop) >= 0.5} onChange={(on) => change(P.loop, on ? 1 : 0)} />
          <Slider
            field="cutoff"
            label="Low-pass"
            value={cutoffToSlider(cutoff)}
            max={100}
            step={0.5}
            text={cutoff >= 20000 ? "Off" : cutoff >= 1000 ? `${(cutoff / 1000).toFixed(1)} kHz` : `${Math.round(cutoff)} Hz`}
            onChange={(v) => change(P.cutoff, sliderToCutoff(v))}
          />
          <Slider field="resonance" label="Resonance" value={value(P.resonance)} max={100} text={`${Math.round(value(P.resonance))}%`} onChange={(v) => change(P.resonance, v)} />
        </section>
      </div>

      <section>
        <h3>Stretch, at the same pitch</h3>
        <Row field="stretch" label="Length">
          <div className="seg" role="group" aria-label="Stretch">
            {(
              [
                [null, "As recorded"],
                ["follow_tempo", "Follow the song"],
                ["fixed", "Fixed"],
              ] as const
            ).map(([mode, label]) => (
              <button
                key={label}
                className={(stretch?.mode ?? null) === mode ? "active" : ""}
                aria-pressed={(stretch?.mode ?? null) === mode}
                disabled={busy || !info}
                onClick={() => void setStretch(mode && { ...settings, mode })}
              >
                {label}
              </button>
            ))}
          </div>
        </Row>
        <Row field="tempo" label="Original tempo">
          <NumberBox label="Original tempo" value={settings.source_bpm} min={20} max={400} unit="BPM" disabled={busy || stretch?.mode !== "follow_tempo"} onCommit={(v) => void setStretch({ ...settings, source_bpm: v })} />
          {info?.tempo && stretch?.mode === "follow_tempo" && Math.abs(info.tempo - settings.source_bpm) > 0.01 && (
            <button className="gitreq-btn" disabled={busy} onClick={() => void setStretch({ ...settings, source_bpm: info.tempo! })}>
              Sounds like {info.tempo}
            </button>
          )}
        </Row>
        <Row field="length" label="Fixed length">
          <NumberBox label="Fixed length" value={settings.ratio * 100} min={25} max={400} unit="%" disabled={busy || stretch?.mode !== "fixed"} onCommit={(v) => void setStretch({ ...settings, ratio: v / 100 })} />
        </Row>
      </section>

      <section data-field="slice">
        <h3>Slice</h3>
        <div className="smp-row">
          <span className="smp-label">Sensitivity</span>
          <input type="range" aria-label="Sensitivity" min={0} max={1} step={0.05} value={sensitivity} onChange={(e) => setSensitivity(e.target.valueAsNumber)} />
          <button className="gitreq-btn" disabled={busy || !info} onClick={() => void findHits()}>
            Find hits
          </button>
          <button className="gitreq-btn default" disabled={busy || !info} onClick={() => void slice()}>
            Slice to pattern
          </button>
        </div>
        <p className="smp-note">
          {cuts.length ? `${cuts.length} slices. ` : ""}Double-click the waveform to add or remove a cut. Each slice gets its own key, from middle C up. If the whole sample is already used in the song, a copy of the channel is sliced.
        </p>
      </section>
    </DialogShell>
  );
};
