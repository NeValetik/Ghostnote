import React, { useRef, useState } from "react";
import { X } from "lucide-react";
import type { AutomationTarget, EffectSlot, ParamInfo, PluginDescriptor } from "../types";
import { Knob } from "./Knob";
import { padReadout, readoutWidth } from "../readout";
import { SOFT_CLIP_ID, SoftClipGraph } from "./SoftClipGraph";

/** A parameter value with a fixed number of decimals, whole numbers from 100 up. */
const fmtParam = (v: number) => (Math.abs(v) >= 100 ? String(Math.round(v)) : v.toFixed(1));

export interface ParamWindowProps {
  /** Where the window first appears; later windows cascade so they don't stack exactly. */
  index: number;
  title: string;
  subtitle: string;
  params: ParamInfo[];
  values: [number, number][];
  automation: (paramId: number) => AutomationTarget;
  onSetParam: (paramId: number, value: number) => void;
  /** Shows a bypass light in the title bar. */
  bypass?: { enabled: boolean; onToggle: () => void };
  /** Drawn above the knobs (Soft Clip's curve). */
  graph?: React.ReactNode;
  /** How much of the effect is heard, as a knob under the parameters. */
  amount?: { value: number; onChange: (v: number) => void };
  onClose: () => void;
  onSetHint: (text: string) => void;
}

/** Windows share one counter so the one you touched last is on top. */
let topZ = 300;

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));

/**
 * A floating window of knobs, for plugins without a window of their own: drag it by the title bar,
 * close it with the ×. Built-in effects use it, and so do plugins that have no editor.
 */
export const ParamWindow: React.FC<ParamWindowProps> = ({
  index,
  title,
  subtitle,
  params,
  values,
  automation,
  onSetParam,
  bypass,
  graph,
  amount,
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
    values.find(([pid]) => pid === id)?.[1] ?? params.find((p) => p.id === id)?.default_value ?? 0;

  return (
    <div
      ref={winRef}
      className={`fxwin ${bypass && !bypass.enabled ? "bypassed" : ""}`}
      style={{ left: pos.x, top: pos.y, zIndex: z }}
      onPointerDown={(e) => {
        e.stopPropagation();
        raise();
      }}
    >
      <div className="fxwin-titlebar" onPointerDown={startDrag}>
        <span className="fxwin-dot" />
        <span className="fxwin-title">{title}</span>
        <span className="fxwin-pill">{subtitle}</span>
        {bypass && (
          <button
            className={`mute-led ${bypass.enabled ? "on" : "off"}`}
            title={bypass.enabled ? "Bypass effect" : "Enable effect"}
            onClick={bypass.onToggle}
          />
        )}
        <button className="fxwin-close" onClick={onClose} title="Close window" aria-label="Close window">
          <X size={13} />
        </button>
      </div>

      <div className="fxwin-body">
        {graph}
        <div className="fxwin-grid">
          {params.map((p) => {
            const cur = value(p.id);
            return (
              <div className="fx-param-cell" key={p.id}>
                <Knob
                  value={cur}
                  min={p.min}
                  max={p.max}
                  defaultValue={p.default_value}
                  size={30}
                  automation={automation(p.id)}
                  bipolar={p.min < 0 && p.max > 0}
                  onChange={(v) => onSetParam(p.id, v)}
                  onHint={(h) => onSetHint(h || `${title} · ${p.name}: ${cur.toFixed(1)} ${p.unit}`)}
                />
                <span className="fx-param-name">{p.name}</span>
                <span className="fx-param-val readout">
                  {padReadout(fmtParam(cur), readoutWidth(p.min, p.max, fmtParam))}
                  {p.unit}
                </span>
              </div>
            );
          })}
        </div>
        {amount && (
          <div className="fxwin-amount" title="How much of this effect is heard. 0% is the untouched signal.">
            <Knob
              value={amount.value}
              min={0}
              max={1}
              defaultValue={1}
              size={30}
              onChange={amount.onChange}
              onHint={(h) => onSetHint(h || `${title} · amount: ${Math.round(amount.value * 100)}%`)}
            />
            <div className="fxwin-amount-text">
              <span className="fx-param-name">Amount</span>
              <span className="fxwin-amount-sub">of the effect that is heard</span>
            </div>
            <span className="fx-param-val readout">{padReadout(`${Math.round(amount.value * 100)}%`, 4)}</span>
          </div>
        )}
      </div>
    </div>
  );
};

export interface EffectWindowProps {
  bus: number;
  slot: number;
  index: number;
  busLabel: string;
  fx: EffectSlot;
  desc: PluginDescriptor;
  onSetParam: (bus: number, slot: number, paramId: number, value: number) => void;
  onSetEnabled: (bus: number, slot: number, enabled: boolean) => void;
  onSetMix: (bus: number, slot: number, mix: number) => void;
  onClose: () => void;
  onSetHint: (text: string) => void;
}

/** A built-in effect's window: its knobs, a bypass light, and its curve if it has one. */
export const EffectWindow: React.FC<EffectWindowProps> = ({
  bus,
  slot,
  index,
  busLabel,
  fx,
  desc,
  onSetParam,
  onSetEnabled,
  onSetMix,
  onClose,
  onSetHint,
}) => {
  const value = (id: number) =>
    fx.param_values.find(([pid]) => pid === id)?.[1] ?? desc.params.find((p) => p.id === id)?.default_value ?? 0;
  return (
    <ParamWindow
      index={index}
      title={fx.name}
      subtitle={`${busLabel} · Slot ${slot + 1}`}
      params={desc.params}
      values={fx.param_values}
      automation={(param) => ({ kind: "fx_param", bus, slot, param })}
      onSetParam={(id, v) => onSetParam(bus, slot, id, v)}
      bypass={{ enabled: fx.enabled, onToggle: () => onSetEnabled(bus, slot, !fx.enabled) }}
      amount={{ value: fx.mix ?? 1, onChange: (v) => onSetMix(bus, slot, v) }}
      graph={
        fx.plugin_id === SOFT_CLIP_ID ? (
          <SoftClipGraph
            drive={value(0)}
            ceiling={value(1)}
            knee={value(2)}
            onChange={(id, v) => onSetParam(bus, slot, id, v)}
            onHint={onSetHint}
          />
        ) : undefined
      }
      onClose={onClose}
      onSetHint={onSetHint}
    />
  );
};
