import React from "react";
import type { Channel, PluginDescriptor } from "../types";
import { Knob } from "./Knob";

interface DeviceRackProps {
  channel: Channel | undefined;
  plugin: PluginDescriptor | undefined;
  onSetParam: (channelId: number, paramId: number, value: number) => void;
  onSetHint: (text: string) => void;
}

const WAVE_NAMES = ["Saw", "Square", "Triangle", "Sine"];

export const DeviceRack: React.FC<DeviceRackProps> = ({
  channel,
  plugin,
  onSetParam,
  onSetHint,
}) => {
  if (!channel) return null;

  const params = plugin?.params ?? [];

  const getVal = (id: number, fallback: number) => {
    const found = channel.param_values.find(([pid]) => pid === id);
    return found ? found[1] : fallback;
  };

  const formatParam = (name: string, val: number, unit: string) => {
    if (name === "Wave") {
      return WAVE_NAMES[Math.round(val)] ?? `${Math.round(val)}`;
    }
    if (unit === "Hz" && val >= 1000) {
      return `${(val / 1000).toFixed(2)}kHz`;
    }
    return `${val < 10 && unit !== "ms" && unit !== "%" ? val.toFixed(2) : Math.round(val)}${unit}`;
  };

  return (
    <footer className="device-rack">
      <div className="device-rack-info">
        <div className="device-rack-title" key={channel.id}>
          <span>{channel.name}</span>
          <span className="item-meta">
            {(plugin?.format ?? "builtin").toUpperCase()}
          </span>
        </div>
        <div className="device-rack-meta">
          {plugin ? `${plugin.name} · ${plugin.vendor}` : channel.plugin_id}
        </div>
        {(plugin?.format === "vst3" || plugin?.format === "vst2") && (
          <button
            className="open-vst-ui-btn"
            onClick={() => onSetHint("Native plugin editor windows are coming soon")}
          >
            Open plugin UI
          </button>
        )}
      </div>

      <div className="device-knobs-strip">
        {params.length === 0 ? (
          <span className="device-empty">No automatable parameters exposed.</span>
        ) : (
          params.map((p, i) => {
            const val = getVal(p.id, p.default_value);
            return (
              <div
                key={`${channel.id}-${p.id}`}
                className="device-knob-cell"
                style={{ animationDelay: `${i * 30}ms` }}
              >
                <Knob
                  value={val}
                  min={p.min}
                  max={p.max}
                  defaultValue={p.default_value}
                  size={34}
                  label={p.name}
                  valueText={formatParam(p.name, val, p.unit)}
                  onChange={(next) => {
                    const snapped = p.name === "Wave" ? Math.round(next) : next;
                    onSetParam(channel.id, p.id, snapped);
                  }}
                  onHint={onSetHint}
                />
              </div>
            );
          })
        )}
      </div>
    </footer>
  );
};
