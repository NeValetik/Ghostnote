import React, { useRef, useState } from "react";
import { X } from "lucide-react";
import type { EffectSlot, PluginDescriptor } from "../types";
import { Knob } from "./Knob";
import { SOFT_CLIP_ID, SoftClipGraph } from "./SoftClipGraph";

export interface EffectWindowProps {
  bus: number;
  slot: number;
  /** Where the window first appears; later windows cascade so they don't stack exactly. */
  index: number;
  busLabel: string;
  fx: EffectSlot;
  desc: PluginDescriptor;
  onSetParam: (bus: number, slot: number, paramId: number, value: number) => void;
  onSetEnabled: (bus: number, slot: number, enabled: boolean) => void;
  onClose: () => void;
  onSetHint: (text: string) => void;
}

/** Windows share one counter so the one you touched last is on top. */
let topZ = 300;

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));

/**
 * A built-in effect in its own floating window, like a plugin's: drag it by the title bar, bypass
 * it from the title bar, close it with the ×. Every parameter is a knob; effects with a curve to
 * show (Soft Clip) draw it above the knobs.
 */
export const EffectWindow: React.FC<EffectWindowProps> = ({
  bus,
  slot,
  index,
  busLabel,
  fx,
  desc,
  onSetParam,
  onSetEnabled,
  onClose,
  onSetHint,
}) => {
  const [pos, setPos] = useState(() => ({
    x: Math.max(16, Math.round(window.innerWidth / 2 - 190) + index * 28),
    y: Math.max(44, Math.round(window.innerHeight / 2 - 180) + index * 28),
  }));
  const [z, setZ] = useState(() => ++topZ);
  const winRef = useRef<HTMLDivElement>(null);

  const raise = () => setZ(++topZ);

  const startDrag = (e: React.PointerEvent) => {
    if ((e.target as HTMLElement).closest("button")) return;
    e.preventDefault();
    raise();
    const sx = e.clientX;
    const sy = e.clientY;
    const ox = pos.x;
    const oy = pos.y;
    const w = winRef.current?.offsetWidth ?? 380;
    const move = (ev: PointerEvent) =>
      setPos({
        x: clamp(ox + ev.clientX - sx, 8 - w + 120, window.innerWidth - 120),
        y: clamp(oy + ev.clientY - sy, 32, window.innerHeight - 60),
      });
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  const value = (id: number) =>
    fx.param_values.find(([pid]) => pid === id)?.[1] ?? desc.params.find((p) => p.id === id)?.default_value ?? 0;

  return (
    <div
      ref={winRef}
      className={`fxwin ${fx.enabled ? "" : "bypassed"}`}
      style={{ left: pos.x, top: pos.y, zIndex: z }}
      onPointerDown={(e) => {
        e.stopPropagation();
        raise();
      }}
    >
      <div className="fxwin-titlebar" onPointerDown={startDrag}>
        <span className="fxwin-dot" />
        <span className="fxwin-title">{fx.name}</span>
        <span className="fxwin-pill">
          {busLabel} · Slot {slot + 1}
        </span>
        <button
          className={`mute-led ${fx.enabled ? "on" : "off"}`}
          title={fx.enabled ? "Bypass effect" : "Enable effect"}
          onClick={() => onSetEnabled(bus, slot, !fx.enabled)}
        />
        <button className="fxwin-close" onClick={onClose} title="Close window" aria-label="Close window">
          <X size={13} />
        </button>
      </div>

      <div className="fxwin-body">
        {fx.plugin_id === SOFT_CLIP_ID && (
          <SoftClipGraph
            drive={value(0)}
            ceiling={value(1)}
            knee={value(2)}
            onChange={(id, v) => onSetParam(bus, slot, id, v)}
            onHint={onSetHint}
          />
        )}
        <div className="fxwin-grid">
          {desc.params.map((p) => {
            const cur = value(p.id);
            return (
              <div className="fx-param-cell" key={p.id}>
                <Knob
                  value={cur}
                  min={p.min}
                  max={p.max}
                  defaultValue={p.default_value}
                  size={30}
                  automation={{ kind: "fx_param", bus, slot, param: p.id }}
                  bipolar={p.min < 0 && p.max > 0}
                  onChange={(v) => onSetParam(bus, slot, p.id, v)}
                  onHint={(h) => onSetHint(h || `${fx.name} · ${p.name}: ${cur.toFixed(1)} ${p.unit}`)}
                />
                <span className="fx-param-name">{p.name}</span>
                <span className="fx-param-val">
                  {Math.abs(cur) >= 100 ? Math.round(cur) : cur.toFixed(1)}
                  {p.unit}
                </span>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
};
