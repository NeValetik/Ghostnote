import React, { useEffect, useState } from "react";
import { Plus, X } from "lucide-react";
import { dawBridge } from "../bridge";
import { MAX_SEND, allTracks, canConnect, trackName } from "../routing";
import type { Channel, MixerInsert, Project } from "../types";
import { Knob, KNOB_NEUTRAL } from "./Knob";
import "./routing.css";

const percent = (level: number) => `${Math.round(level * 100)}%`;

/** A track's own name. Empty means it goes by the instruments in it. */
const NameField: React.FC<{ name: string; fallback: string; onRename: (name: string | null) => void }> = ({
  name,
  fallback,
  onRename,
}) => {
  const [text, setText] = useState(name);
  useEffect(() => setText(name), [name]);
  const save = () => {
    if (text.trim() !== name) onRename(text.trim() || null);
  };
  return (
    <input
      className="routing-name"
      value={text}
      placeholder={fallback}
      maxLength={40}
      aria-label="Mixer track name"
      onChange={(e) => setText(e.target.value)}
      onBlur={save}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") e.currentTarget.blur();
        if (e.key === "Escape") setText(name);
      }}
    />
  );
};

interface InsertRoutingProps {
  /** The mixer track (1-based). */
  track: number;
  channels: Channel[];
  mixer: MixerInsert[];
  onProject: (project: Project) => void;
  onSetSendLevel: (track: number, target: number, level: number) => void;
  onSetHint: (text: string) => void;
}

/** Where a mixer track goes: its name, its output (the master or a group) and its sends. */
export const InsertRouting: React.FC<InsertRoutingProps> = ({
  track,
  channels,
  mixer,
  onProject,
  onSetSendLevel,
  onSetHint,
}) => {
  const insert = mixer[track - 1];
  const sends = insert?.sends ?? [];
  const output = insert?.output ?? null;
  const name = (t: number) => trackName(channels, mixer, t);
  const label = (t: number) => (name(t) === `Insert ${t}` ? name(t) : `${t} · ${name(t)}`);
  const run = (change: Promise<Project>, done: string) =>
    void change.then(
      (project) => {
        onProject(project);
        onSetHint(done);
      },
      (err) => onSetHint(String(err))
    );

  // What it goes into already can't make a new circle.
  const outputs = allTracks.filter((t) => t === output || canConnect(mixer, track, t));
  const sendable = allTracks.filter((t) => t !== output && !sends.some((s) => s.target === t) && canConnect(mixer, track, t));
  const members = allTracks.filter((t) => mixer[t - 1]?.output === track);
  const unnamed = mixer.map((m, i) => (i === track - 1 ? { ...m, name: null } : m));

  return (
    <div className="routing">
      <label className="routing-row">
        <span className="routing-label">Name</span>
        <NameField
          key={track}
          name={insert?.name ?? ""}
          fallback={trackName(channels, unnamed, track)}
          onRename={(next) => run(dawBridge.setInsertName(track, next), next ? `Mixer track ${track} is now “${next}”` : `Mixer track ${track} goes by its instruments`)}
        />
      </label>

      <label className="routing-row">
        <span className="routing-label">Output</span>
        <select
          value={output ?? "master"}
          onChange={(e) => {
            const v = e.target.value;
            if (v === "new") return run(dawBridge.createGroup(track), `${name(track)} is in a new group`);
            const next = v === "master" ? null : Number(v);
            run(dawBridge.setInsertOutput(track, next), `${name(track)} → ${next === null ? "Master" : name(next)}`);
          }}
        >
          <option value="master">Master</option>
          {outputs.map((t) => (
            <option key={t} value={t}>
              {label(t)}
            </option>
          ))}
          <option value="new">New group</option>
        </select>
      </label>

      {members.length > 0 && (
        <div className="routing-members" title={members.map(name).join(", ")}>
          Group of {members.map(name).join(", ")}
        </div>
      )}

      {sends.map((send) => (
        <div className="routing-row" key={send.target}>
          <span className="routing-label">Send</span>
          <span className="routing-target" title={label(send.target)}>
            {label(send.target)}
          </span>
          <Knob
            value={send.level}
            min={0}
            max={MAX_SEND}
            defaultValue={1}
            size={16}
            accent={KNOB_NEUTRAL}
            onChange={(level) => onSetSendLevel(track, send.target, level)}
            onHint={(h) => onSetHint(h || `Send to ${name(send.target)}: ${percent(send.level)}`)}
          />
          <span className="routing-level">{percent(send.level)}</span>
          <button
            className="fx-mini-btn"
            title="Remove send"
            aria-label={`Remove send to ${name(send.target)}`}
            onClick={() => run(dawBridge.setInsertSend(track, send.target, null), `Removed the send to ${name(send.target)}`)}
          >
            <X size={10} />
          </button>
        </div>
      ))}

      {sendable.length > 0 && (
        <label className="routing-add" title="Sends a copy of this track, after its fader, to another one">
          <Plus size={11} />
          <select
            value=""
            aria-label="Add a send"
            onChange={(e) => {
              const target = Number(e.target.value);
              run(dawBridge.setInsertSend(track, target, 0.5), `${name(track)} sends to ${name(target)}`);
            }}
          >
            <option value="" disabled>
              Add a send…
            </option>
            {sendable.map((t) => (
              <option key={t} value={t}>
                {label(t)}
              </option>
            ))}
          </select>
        </label>
      )}
    </div>
  );
};

interface SidechainPickerProps {
  bus: number;
  slot: number;
  /** The track the effect listens to, or null for its own input. */
  source: number | null;
  channels: Channel[];
  mixer: MixerInsert[];
  onProject: (project: Project) => void;
  onSetHint: (text: string) => void;
}

/** Picks the mixer track an effect listens to, e.g. a bass compressor that ducks to the kick. */
export const SidechainPicker: React.FC<SidechainPickerProps> = ({ bus, slot, source, channels, mixer, onProject, onSetHint }) => {
  const sources = allTracks.filter((t) => t === source || bus === 0 || canConnect(mixer, t, bus));
  const name = (t: number) => trackName(channels, mixer, t);
  return (
    <label
      className="routing-sidechain"
      title="The effect reacts to this track instead of its own sound. It keeps working when that track is muted."
    >
      <span className="fx-param-name">Sidechain</span>
      <select
        value={source ?? ""}
        onChange={(e) => {
          const next = e.target.value === "" ? null : Number(e.target.value);
          dawBridge.setFxSidechain(bus, slot, next).then(
            (project) => {
              onProject(project);
              onSetHint(next === null ? "Listens to its own sound" : `Listens to ${name(next)}`);
            },
            (err) => onSetHint(String(err))
          );
        }}
      >
        <option value="">Own sound</option>
        {sources.map((t) => (
          <option key={t} value={t}>
            {name(t) === `Insert ${t}` ? name(t) : `${t} · ${name(t)}`}
          </option>
        ))}
      </select>
    </label>
  );
};
