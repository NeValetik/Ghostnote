import React, { useEffect, useRef, useState } from "react";
import { Check, Speaker } from "lucide-react";
import { usePopup } from "../actions/popups";
import { dawBridge } from "../bridge";
import type { AudioOutputs } from "../types";

const STORAGE_KEY = "depeche.audioOutput";

/** The output picked by name last time, or null for the system default. */
export function savedAudioOutput(): string | null {
  try {
    return localStorage.getItem(STORAGE_KEY);
  } catch {
    return null;
  }
}

function saveAudioOutput(name: string | null) {
  try {
    if (name == null) localStorage.removeItem(STORAGE_KEY);
    else localStorage.setItem(STORAGE_KEY, name);
  } catch {
    /* storage unavailable: the choice lasts until the app closes */
  }
}

interface AudioOutputMenuProps {
  deviceName: string;
  sampleRate: number;
  live: boolean;
  onSetHint: (text: string) => void;
}

/** The status bar's output device: click to pick another, or follow the system default. */
export const AudioOutputMenu: React.FC<AudioOutputMenuProps> = ({ deviceName, sampleRate, live, onSetHint }) => {
  const [open, setOpen] = usePopup("audio-output");
  const [outputs, setOutputs] = useState<AudioOutputs | null>(null);
  const [busy, setBusy] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    let alive = true;
    void dawBridge.listAudioOutputs().then((o) => alive && setOutputs(o));
    const onDown = (e: PointerEvent) => {
      if (!rootRef.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    window.addEventListener("pointerdown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      alive = false;
      window.removeEventListener("pointerdown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  const pick = async (name: string | null) => {
    setBusy(true);
    try {
      const o = await dawBridge.setAudioOutput(name);
      setOutputs(o);
      saveAudioOutput(name);
      onSetHint(name == null ? `Audio follows the system default · ${o.current}` : `Audio output: ${o.current}`);
      setOpen(false);
    } catch (err) {
      onSetHint(String(err));
    } finally {
      setBusy(false);
    }
  };

  const selected = outputs?.selected ?? null;

  return (
    <div className="audio-out" ref={rootRef}>
      <button
        className={`status-item audio-out-btn ${open ? "open" : ""}`}
        onClick={() => setOpen((o) => !o)}
        title="Audio output — click to change"
      >
        <span className={`status-dot ${live ? "live" : ""}`} />
        {deviceName} · {(sampleRate / 1000).toFixed(1)} kHz
      </button>
      {open && (
        <div className={`audio-out-menu ${busy ? "busy" : ""}`} role="menu">
          <div className="menu-label">Audio output</div>
          <button className={selected == null ? "chosen" : ""} onClick={() => void pick(null)} disabled={busy}>
            <span className="audio-out-check">{selected == null && <Check size={12} />}</span>
            <span className="audio-out-name">
              System default
              <span className="audio-out-sub">Follows Windows when you switch outputs</span>
            </span>
          </button>
          <div className="menu-sep" />
          {outputs == null ? (
            <div className="audio-out-empty">Looking for devices…</div>
          ) : outputs.devices.length === 0 ? (
            <div className="audio-out-empty">No output devices found</div>
          ) : (
            outputs.devices.map((d) => (
              <button
                key={d}
                className={selected === d ? "chosen" : ""}
                onClick={() => void pick(d)}
                disabled={busy}
              >
                <span className="audio-out-check">{selected === d && <Check size={12} />}</span>
                <span className="audio-out-name">{d}</span>
                {d === outputs.current && <Speaker size={11} className="audio-out-playing" />}
              </button>
            ))
          )}
        </div>
      )}
    </div>
  );
};
