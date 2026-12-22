import React, { useEffect, useRef, useState } from "react";
import { Check, Piano } from "lucide-react";
import { usePopup } from "../actions/popups";
import { dawBridge } from "../bridge";

const STORAGE_KEY = "ghostnote.midiInput";

function savedInput(): string | null {
  try {
    return localStorage.getItem(STORAGE_KEY);
  } catch {
    return null;
  }
}

function saveInput(name: string | null) {
  try {
    if (name == null) localStorage.removeItem(STORAGE_KEY);
    else localStorage.setItem(STORAGE_KEY, name);
  } catch {
    /* storage unavailable: the choice lasts until the app closes */
  }
}

interface Props {
  selectedChannelId: number;
  onSetHint: (text: string) => void;
}

/** The status bar's MIDI input: pick a keyboard or controller, and its notes play the selected channel. */
export const MidiInputMenu: React.FC<Props> = ({ selectedChannelId, onSetHint }) => {
  const [open, setOpen] = usePopup("midi-input");
  const [inputs, setInputs] = useState<string[] | null>(null);
  const [connected, setConnected] = useState<string | null>(null);
  const [flash, setFlash] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);

  // Hardware notes play whichever channel is selected.
  useEffect(() => {
    void dawBridge.setMidiTarget(selectedChannelId);
  }, [selectedChannelId]);

  // Connect to the keyboard used last time: at the start, and whenever it is plugged in again.
  const latest = useRef({ connected, onSetHint });
  latest.current = { connected, onSetHint };
  const busy = useRef(false);
  useEffect(() => {
    let alive = true;
    let started = false;
    const look = async () => {
      const name = savedInput();
      if (!name || busy.current) return;
      busy.current = true;
      try {
        const there = (await dawBridge.listMidiInputs()).includes(name);
        const now = latest.current.connected;
        if (there && now !== name) {
          const c = await dawBridge.connectMidiInput(name);
          if (alive && c) {
            setConnected(c);
            if (started) latest.current.onSetHint(`${c} is connected again`);
          }
        } else if (!there && now === name) {
          await dawBridge.connectMidiInput(null);
          if (alive) {
            setConnected(null);
            latest.current.onSetHint(`${name} was unplugged. It connects again by itself when it is back`);
          }
        }
      } catch {
        // Another program may hold it; the next look tries again.
      }
      started = true;
      busy.current = false;
    };
    void look();
    const id = window.setInterval(() => void look(), 3000);
    return () => {
      alive = false;
      window.clearInterval(id);
    };
  }, []);

  // A short light when notes arrive.
  useEffect(() => {
    let timer: number | undefined;
    const stop = dawBridge.onMidiActivity((e) => {
      if (!e.on) return;
      setFlash(true);
      window.clearTimeout(timer);
      timer = window.setTimeout(() => setFlash(false), 140);
    });
    return () => {
      stop();
      window.clearTimeout(timer);
    };
  }, []);

  useEffect(() => {
    if (!open) return;
    let alive = true;
    setInputs(null);
    void dawBridge
      .listMidiInputs()
      .then((l) => alive && setInputs(l))
      .catch((err) => {
        if (alive) setInputs([]);
        onSetHint(String(err));
      });
    const onDown = (e: PointerEvent) => {
      if (!rootRef.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    window.addEventListener("pointerdown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      alive = false;
      window.removeEventListener("pointerdown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [open, onSetHint]);

  const pick = async (name: string | null) => {
    busy.current = true;
    try {
      const c = await dawBridge.connectMidiInput(name);
      setConnected(c);
      saveInput(c);
      onSetHint(c ? `MIDI input: ${c}. Notes play the selected channel.` : "MIDI input disconnected");
      setOpen(false);
    } catch (err) {
      onSetHint(String(err));
    }
    busy.current = false;
  };

  return (
    <div className="audio-out" ref={rootRef}>
      <button
        className={`status-item audio-out-btn ${open ? "open" : ""}`}
        onClick={() => setOpen((o) => !o)}
        title="MIDI keyboard or controller — click to choose"
      >
        <Piano size={12} className={`midi-light ${flash ? "on" : ""}`} />
        {connected ?? "No MIDI"}
      </button>
      {open && (
        <div className="audio-out-menu" role="menu">
          <div className="menu-label">MIDI input</div>
          <button className={connected == null ? "chosen" : ""} onClick={() => void pick(null)}>
            <span className="audio-out-check">{connected == null && <Check size={12} />}</span>
            <span className="audio-out-name">None</span>
          </button>
          <div className="menu-sep" />
          {inputs == null ? (
            <div className="audio-out-empty">Looking for devices…</div>
          ) : inputs.length === 0 ? (
            <div className="audio-out-empty">No MIDI keyboards found. Plug one in and reopen this menu.</div>
          ) : (
            inputs.map((n) => (
              <button key={n} className={connected === n ? "chosen" : ""} onClick={() => void pick(n)}>
                <span className="audio-out-check">{connected === n && <Check size={12} />}</span>
                <span className="audio-out-name">{n}</span>
              </button>
            ))
          )}
        </div>
      )}
    </div>
  );
};
