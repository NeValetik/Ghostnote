import React, { useEffect, useRef } from "react";
import { dawBridge } from "../bridge";
import { DEESSER_ID, GATE_ID, STRIP_ID, TUNE_ID, noteName } from "../vocal";

/** Effects that show what they are doing right now, and the most they can show in dB. */
const REDUCES: Record<string, { label: string; full: number }> = {
  [GATE_ID]: { label: "Closed by", full: 60 },
  [DEESSER_ID]: { label: "Softened by", full: 18 },
  [STRIP_ID]: { label: "Pressed by", full: 18 },
};

export const hasLiveMeter = (pluginId: string) => pluginId === TUNE_ID || pluginId in REDUCES;

/** What a vocal effect is doing right now: the note sung and the note it becomes, or the gain it takes away. */
export const FxLiveMeter: React.FC<{ bus: number; slot: number; pluginId: string }> = ({ bus, slot, pluginId }) => {
  const a = useRef<HTMLSpanElement>(null);
  const b = useRef<HTMLSpanElement>(null);
  const mover = useRef<HTMLDivElement>(null);
  const tune = pluginId === TUNE_ID;
  const reduces = REDUCES[pluginId];

  useEffect(() => {
    let alive = true;
    let asking = false;
    const show = ([first, second]: number[]) => {
      const el = mover.current;
      if (!el || !a.current) return;
      if (tune) {
        const singing = first > 0;
        a.current.textContent = singing ? noteName(first) : "–";
        if (b.current) b.current.textContent = singing ? noteName(second, false) : "–";
        const off = Math.max(-1, Math.min(1, first - second));
        el.style.opacity = singing ? "1" : "0";
        el.style.left = `${50 + off * 48}%`;
      } else {
        const db = Math.abs(first);
        a.current.textContent = `${db < 0.05 ? "0.0" : `−${db.toFixed(1)}`} dB`;
        el.style.width = `${Math.min(100, (db / reduces.full) * 100)}%`;
      }
    };
    const timer = window.setInterval(() => {
      if (asking) return;
      asking = true;
      dawBridge
        .getFxMeters(bus, slot)
        .then((m) => alive && show(m))
        .catch(() => {})
        .finally(() => (asking = false));
    }, 50);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [bus, slot, tune, reduces]);

  if (tune) {
    return (
      <div className="fx-live" title="The note being sung, and the note it is moved to">
        <span className="fx-live-lbl">Sung</span>
        <span className="fx-live-val wide" ref={a}>
          –
        </span>
        <div className="fx-live-track pitch">
          <div className="fx-live-needle" ref={mover} />
        </div>
        <span className="fx-live-lbl">Moved to</span>
        <span className="fx-live-val" ref={b}>
          –
        </span>
      </div>
    );
  }
  return (
    <div className="fx-live" title="How much this effect turns the voice down right now">
      <span className="fx-live-lbl">{reduces.label}</span>
      <div className="fx-live-track">
        <div className="fx-live-cut" ref={mover} />
      </div>
      <span className="fx-live-val wide" ref={a}>
        0.0 dB
      </span>
    </div>
  );
};
