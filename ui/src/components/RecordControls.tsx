import React, { useEffect, useRef, useState } from "react";
import { ChevronDown, ChevronRight, Circle, Square } from "lucide-react";
import { dawBridge, isTauri } from "../bridge";
import type { AudioInput, MonitorMode, Project, Telemetry, VocalChain } from "../types";
import type { Recorder, RecordSettings } from "../recorder";
import { currentChain } from "../vocal";
import { LevelMeter, type LevelAdvice } from "./LevelMeter";
import "./recording.css";

interface RecordControlsProps {
  recorder: Recorder;
  project: Project;
  telemetryRef: React.MutableRefObject<Telemetry>;
  onMetronomeToggle: () => void;
  onProject: (p: Project) => void;
  onSetHint: (text: string) => void;
}

/** The transport's Record button, and next to it the settings: one click to record, the rest on demand. */
export const RecordControls: React.FC<RecordControlsProps> = (props) => {
  const { recorder, telemetryRef } = props;
  const { phase, panelOpen, setPanelOpen } = recorder;
  const rootRef = useRef<HTMLDivElement>(null);
  const label = useRef<HTMLSpanElement>(null);

  // The beats left of the count-in, on the button itself.
  useEffect(() => {
    if (phase !== "count_in") return;
    let raf = 0;
    const tick = () => {
      if (label.current) label.current.textContent = String(Math.max(1, Math.ceil(telemetryRef.current.count_in ?? 0)));
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [phase, telemetryRef]);

  useEffect(() => {
    if (!panelOpen) return;
    const onDown = (e: PointerEvent) => {
      if (!rootRef.current?.contains(e.target as Node)) setPanelOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setPanelOpen(false);
    };
    window.addEventListener("pointerdown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointerdown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [panelOpen, setPanelOpen]);

  const on = phase !== "off";
  return (
    <div className="rec-controls" ref={rootRef}>
      <button
        className={`tr-btn rec ${on ? `on ${phase}` : ""}`}
        onClick={recorder.toggle}
        disabled={phase === "saving" || phase === "starting"}
        title={on ? "Stop recording (Space)" : `Record onto track ${recorder.track + 1} (Shift+R)`}
        aria-label={on ? "Stop recording" : "Record"}
      >
        {phase === "count_in" ? (
          <span ref={label} className="rec-count" />
        ) : on ? (
          <Square size={10} fill="currentColor" />
        ) : (
          <Circle size={10} fill="currentColor" />
        )}
      </button>
      <button
        className={`tr-btn rec-more ${panelOpen ? "open" : ""}`}
        onClick={() => setPanelOpen(!panelOpen)}
        title="Recording settings: microphone, count-in, hearing yourself, voice effects"
        aria-label="Recording settings"
        aria-expanded={panelOpen}
      >
        <ChevronDown size={11} />
      </button>
      {panelOpen && <RecordPanel {...props} />}
    </div>
  );
};

/* ================================================================== the settings */

interface SegProps<T> {
  value: T;
  options: { value: T; label: string; title?: string }[];
  onChange: (v: T) => void;
  disabled?: boolean;
}

function Seg<T extends string | number | null>({ value, options, onChange, disabled }: SegProps<T>) {
  return (
    <div className="seg rec-seg">
      {options.map((o) => (
        <button key={String(o.value)} className={value === o.value ? "active" : ""} onClick={() => onChange(o.value)} title={o.title} disabled={disabled}>
          {o.label}
        </button>
      ))}
    </div>
  );
}

const COUNT_INS: SegProps<RecordSettings["countInBars"]>["options"] = [
  { value: 0, label: "Off", title: "Start recording at once" },
  { value: 1, label: "1 bar" },
  { value: 2, label: "2 bars" },
];

const MONITORS: SegProps<MonitorMode>["options"] = [
  { value: "off", label: "Off" },
  { value: "direct", label: "Direct", title: "Your voice as it is, with the least delay" },
  { value: "effects", label: "With effects", title: "Through the track's effects, as it will sound in the song" },
];

const LOOPS: SegProps<number | null>["options"] = [
  { value: null, label: "Off" },
  { value: 2, label: "2" },
  { value: 4, label: "4" },
  { value: 8, label: "8" },
  { value: 16, label: "16" },
];

const ADVICE: Record<LevelAdvice, string> = {
  silent: "No sound at all. Is this the right microphone, and is it switched on?",
  quiet: "Sing or play: the loudest moments should reach the lighter part.",
  good: "Good level.",
  loud: "Too loud: turn it down, or move away from the microphone.",
};

const RecordPanel: React.FC<RecordControlsProps> = ({ recorder, project, telemetryRef, onMetronomeToggle, onProject, onSetHint }) => {
  const { settings, set, busy, insert } = recorder;
  const [inputs, setInputs] = useState<AudioInput[] | null>(null);
  const [chains, setChains] = useState<VocalChain[]>([]);
  const [advice, setAdvice] = useState<LevelAdvice>("quiet");
  const [advanced, setAdvanced] = useState(() => settings.loopBars !== null || settings.offsetMs !== 0);
  const [applying, setApplying] = useState(false);
  const [latency, setLatency] = useState(0);

  useEffect(() => {
    let alive = true;
    void dawBridge.listAudioInputs().then((l) => alive && setInputs(l), () => alive && setInputs([]));
    void dawBridge.vocalChains().then((c) => alive && setChains(c), () => {});
    const timer = window.setInterval(() => setLatency(telemetryRef.current.latency_ms ?? 0), 400);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [telemetryRef]);

  const device = inputs?.find((d) => (settings.device === null ? d.is_default : d.name === settings.device));
  const channels = device?.channels ?? 1;
  const effects = insert === null ? undefined : project.mixer[insert - 1]?.effects;
  const chain = currentChain(effects, chains);
  const others = !chain && (effects ?? []).some(Boolean);

  const pickChain = async (id: string) => {
    if (insert === null) return;
    setApplying(true);
    try {
      onProject(await dawBridge.applyVocalChain(insert, id || null));
      const picked = chains.find((c) => c.id === id);
      onSetHint(picked ? `${picked.name}: ${picked.effects.join(" → ")} · on mixer track ${insert}` : "Voice effects removed");
    } catch (e) {
      onSetHint(String(e));
    } finally {
      setApplying(false);
    }
  };

  return (
    <div className="rec-panel" role="dialog" aria-label="Recording settings">
      {!isTauri && <div className="rec-note">Recording works in the desktop app. This preview only shows the settings.</div>}

      <label className="rec-row">
        <span className="rec-lbl">Microphone</span>
        <select value={settings.device ?? ""} disabled={busy} onChange={(e) => set({ device: e.target.value || null, source: "auto" })}>
          <option value="">System default{device && settings.device === null ? ` · ${device.name}` : ""}</option>
          {inputs?.map((d) => (
            <option key={d.name} value={d.name}>
              {d.name}
            </option>
          ))}
          {settings.device && inputs && !inputs.some((d) => d.name === settings.device) && (
            <option value={settings.device}>{settings.device} (not connected)</option>
          )}
        </select>
      </label>
      {channels > 1 && (
        <label className="rec-row">
          <span className="rec-lbl">Input</span>
          <select value={settings.source} disabled={busy} onChange={(e) => set({ source: e.target.value })}>
            <option value="auto">Automatic</option>
            {Array.from({ length: channels }, (_, i) => (
              <option key={i} value={String(i + 1)}>
                Input {i + 1}
              </option>
            ))}
            {Array.from({ length: Math.floor(channels / 2) }, (_, i) => (
              <option key={`s${i}`} value={`${i * 2 + 1}+${i * 2 + 2}`}>
                Inputs {i * 2 + 1} and {i * 2 + 2}, stereo
              </option>
            ))}
          </select>
        </label>
      )}
      <div className="rec-row">
        <span className="rec-lbl">Level</span>
        <LevelMeter telemetryRef={telemetryRef} onAdvice={setAdvice} />
      </div>
      <div className="rec-row">
        <span className="rec-lbl" />
        <input
          type="range"
          min={-24}
          max={24}
          step={0.5}
          value={settings.gainDb}
          onChange={(e) => set({ gainDb: Number(e.target.value) })}
          onDoubleClick={() => set({ gainDb: 0 })}
          title="Microphone volume · double-click for 0 dB"
        />
        <span className="rec-val">{`${settings.gainDb > 0 ? "+" : ""}${settings.gainDb.toFixed(1)} dB`}</span>
      </div>
      <div className={`rec-sub ${recorder.inputError || advice === "loud" || advice === "silent" ? "bad" : ""}`}>{recorder.inputError ?? ADVICE[advice]}</div>

      <div className="rec-line" />

      <div className="rec-row">
        <span className="rec-lbl">Count-in</span>
        <Seg value={settings.countInBars} options={COUNT_INS} onChange={(countInBars) => set({ countInBars })} disabled={busy} />
        <label className="rec-check" title="Keep the metronome going while you record">
          <input type="checkbox" checked={project.metronome} onChange={onMetronomeToggle} />
          Metronome
        </label>
      </div>
      <div className="rec-row">
        <span className="rec-lbl">Hear yourself</span>
        <Seg value={settings.monitor} options={MONITORS} onChange={(monitor) => set({ monitor })} />
      </div>
      {settings.monitor !== "off" && (
        <div className="rec-sub">
          Use headphones, or the microphone will pick up the speakers.
          {settings.monitor === "effects" && latency >= 12 && ` The effects delay you by ${Math.round(latency)} ms; Direct doesn't.`}
        </div>
      )}

      <label className="rec-row">
        <span className="rec-lbl">Voice effects</span>
        <select
          value={chain?.id ?? (others ? "own" : "")}
          disabled={applying || busy || insert === null}
          onChange={(e) => void pickChain(e.target.value)}
          title={chain?.about}
        >
          <option value="">None</option>
          {others && (
            <option value="own" disabled>
              Your own
            </option>
          )}
          {chains.map((c) => (
            <option key={c.id} value={c.id}>
              {c.name}
            </option>
          ))}
        </select>
      </label>
      <div className="rec-sub">
        {chain
          ? `${chain.about}. Change every knob on mixer track ${insert}. The recording itself stays clean.`
          : "Tuning, compression, echo and more, ready to use. The recording itself stays clean."}
      </div>

      <div className="rec-line" />

      <button className="rec-adv" onClick={() => setAdvanced((v) => !v)} aria-expanded={advanced}>
        {advanced ? <ChevronDown size={11} /> : <ChevronRight size={11} />} More
      </button>
      {advanced && (
        <>
          <div className="rec-row">
            <span className="rec-lbl">Repeat bars</span>
            <Seg value={settings.loopBars} options={LOOPS} onChange={(loopBars) => set({ loopBars })} disabled={busy} />
          </div>
          <div className="rec-sub">Sing the same part again and again, then pick the best take.</div>
          <div className="rec-row">
            <span className="rec-lbl">Timing</span>
            <input
              className="rec-num"
              type="number"
              min={-500}
              max={500}
              value={settings.offsetMs}
              disabled={busy}
              onChange={(e) => set({ offsetMs: Math.max(-500, Math.min(500, Math.round(Number(e.target.value) || 0))) })}
              title="Moves takes earlier (positive) or later (negative)"
            />
            <span className="rec-unit">ms earlier</span>
            <button className="rec-btn" onClick={() => void recorder.measureDelay()} disabled={busy || !isTauri || !recorder.input}>
              {recorder.measuring ? "Listening…" : "Measure"}
            </button>
          </div>
          <div className="rec-sub">If takes sound late, press Measure with the speakers on: it plays clicks and listens to them.</div>
        </>
      )}
      <div className="rec-foot">Records onto track {recorder.track + 1}. To choose another, press the ● next to it in the playlist.</div>
    </div>
  );
};
