import React, { useState } from "react";
import type { Channel, PluginDescriptor } from "../types";
import { Knob } from "./Knob";
import { usePaneFocus } from "../paneFocus";
import { PluginIcon } from "./PluginIcon";

interface DeviceRackProps {
  channel: Channel | undefined;
  plugin: PluginDescriptor | undefined;
  onSetParam: (channelId: number, paramId: number, value: number) => void;
  onSetHint: (text: string) => void;
  onOpenEditor: (channelId: number) => void;
}

const WAVE_NAMES = ["Saw", "Square", "Triangle", "Sine"];

export const DeviceRack: React.FC<DeviceRackProps> = ({
  channel,
  plugin,
  onSetParam,
  onSetHint,
  onOpenEditor,
}) => {
  const [filter, setFilter] = useState("");
  const pane = usePaneFocus("device");
  if (!channel) return null;

  const allParams = plugin?.params ?? [];
  const q = filter.trim().toLowerCase();
  const params = q ? allParams.filter((p) => p.name.toLowerCase().includes(q)) : allParams;
  const isVst = plugin?.format === "vst3" || plugin?.format === "vst2";

  const getVal = (id: number, fallback: number) => {
    const found = channel.param_values.find(([pid]) => pid === id);
    return found ? found[1] : fallback;
  };

  const formatParam = (name: string, val: number, unit: string) => {
    if (name === "Wave") {
      return WAVE_NAMES[Math.round(val)] ?? `${Math.round(val)}`;
    }
    if (unit.includes("|")) return unit.split("|")[Math.round(val)] ?? "";
    if (isVst) {
      // VST parameters are normalized 0–1; show them as a percentage.
      return `${Math.round(val * 100)}%`;
    }
    if (unit === "Hz" && val >= 1000) {
      return `${(val / 1000).toFixed(2)}kHz`;
    }
    return `${val < 10 && unit !== "ms" && unit !== "%" ? val.toFixed(2) : Math.round(val)}${unit}`;
  };

  return (
    <footer className="device-rack" {...pane.paneProps}>
      <div className="device-rack-info">
        <div className="device-rack-title" key={channel.id}>
          {isVst && plugin && <PluginIcon name={plugin.name} size={20} />}
          <span>{channel.name}</span>
          <span className="item-meta">
            {(plugin?.format ?? "builtin").toUpperCase()}
          </span>
        </div>
        <div className="device-rack-meta">
          {plugin ? `${plugin.name} · ${plugin.vendor}` : channel.plugin_id}
        </div>
        {isVst && (
          <button className="open-vst-ui-btn" onClick={() => onOpenEditor(channel.id)}>
            Open plugin window
          </button>
        )}
        {allParams.length > 12 && (
          <input
            className="device-param-search"
            placeholder={`Search ${allParams.length} parameters`}
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            onKeyDown={(e) => e.stopPropagation()}
          />
        )}
      </div>

      <div className="device-knobs-strip">
        {params.length === 0 ? (
          <span className="device-empty">
            {q ? `No parameters match “${filter}”.` : "No automatable parameters exposed."}
          </span>
        ) : (
          params.map((p, i) => {
            const val = getVal(p.id, p.default_value);
            return (
              <div
                key={`${channel.id}-${p.id}`}
                className="device-knob-cell"
                style={{ animationDelay: `${Math.min(i, 16) * 30}ms` }}
              >
                <Knob
                  value={val}
                  min={p.min}
                  max={p.max}
                  defaultValue={p.default_value}
                  size={34}
                  automation={{ kind: "channel_param", channel: channel.id, param: p.id }}
                  label={p.name}
                  valueText={formatParam(p.name, val, p.unit)}
                  onChange={(next) => {
                    const snapped = p.name === "Wave" || p.unit.includes("|") ? Math.round(next) : next;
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
