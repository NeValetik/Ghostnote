import React from "react";
import { X } from "lucide-react";
import { NumberBox } from "../components/NumberBox";
import { DialogShell } from "../dialogs/DialogShell";
import type { Project, Signature, TimeChange } from "../types";
import { FOUR_FOUR, MAX_BPM, MIN_BPM, SongGrid, signatureText, songGrid, songTime } from "./songTime";
import "./tempo.css";

export interface TempoDialogContext {
  project: Project;
  onChange: (bpm: number, changes: TimeChange[]) => void;
  /** Adds a change at the playhead, or after the last one. */
  onAdd: () => void;
}

const COMMON = ["2/4", "3/4", "4/4", "5/4", "6/4", "7/4", "3/8", "5/8", "6/8", "7/8", "9/8", "12/8"];
const SAME = "same";

const parse = (text: string): Signature => {
  const [beats, unit] = text.split("/").map(Number);
  return { beats, unit };
};

const SignatureSelect: React.FC<{ label: string; value: Signature | null; optional?: boolean; onPick: (s: Signature | null) => void }> = ({ label, value, optional, onPick }) => {
  const now = value ? signatureText(value) : SAME;
  const options = value && !COMMON.includes(now) ? [now, ...COMMON] : COMMON;
  return (
    <select aria-label={label} value={now} onChange={(e) => onPick(e.target.value === SAME ? null : parse(e.target.value))}>
      {(optional || !value) && <option value={SAME}>as before</option>}
      {options.map((o) => (
        <option key={o}>{o}</option>
      ))}
    </select>
  );
};

/** The song's tempo and time signature, and everywhere they change. */
export const TempoDialog: React.FC<{ ctx: TempoDialogContext; onClose: () => void }> = ({ ctx, onClose }) => {
  const { project, onChange, onAdd } = ctx;
  const changes = project.time_changes ?? [];
  const start = changes.find((c) => c.bar === 0);
  const later = changes.filter((c) => c.bar > 0);
  const grid = songGrid(project);
  const time = songTime(project);
  const nextId = Math.max(0, ...changes.map((c) => c.id)) + 1;

  const setStart = (signature: Signature) =>
    onChange(project.bpm, [{ id: start?.id ?? nextId, bar: 0, signature }, ...later]);
  const update = (id: number, to: Partial<TimeChange>) => onChange(project.bpm, changes.map((c) => (c.id === id ? { ...c, ...to } : c)));
  const move = (c: TimeChange, bar: number) => {
    // Bars are counted without the change itself: it starts a bar wherever it is.
    const at = new SongGrid(changes.filter((o) => o.id !== c.id)).at(Math.round(bar) - 1);
    if (at > 0) onChange(project.bpm, changes.filter((o) => o.id === c.id || o.bar !== at).map((o) => (o.id === c.id ? { ...o, bar: at } : o)));
  };

  return (
    <DialogShell title="Tempo and time signature" onClose={onClose} width={460} hint="Changes are heard when the whole song plays. A pattern on its own plays at the first tempo.">
      <div className="tempo-row" data-field="start">
        <span className="tempo-where">The song starts at</span>
        <NumberBox label="Tempo at the start" value={project.bpm} min={MIN_BPM} max={MAX_BPM} unit="BPM" onCommit={(v) => onChange(v, changes)} />
        <SignatureSelect label="Time signature at the start" value={start?.signature ?? FOUR_FOUR} onPick={(s) => s && setStart(s)} />
      </div>
      <div className="tempo-list" data-field="changes">
        {later.map((c) => (
          <div className="tempo-row" key={c.id}>
            <span className="tempo-where">
              From bar
              <NumberBox label="Bar" value={grid.index(c.bar) + 1} min={2} max={9999} onCommit={(v) => move(c, v)} />
            </span>
            {c.bpm != null ? (
              <NumberBox label="Tempo" value={c.bpm} min={MIN_BPM} max={MAX_BPM} unit="BPM" onCommit={(v) => update(c.id, { bpm: v })} />
            ) : (
              <button className="tempo-same" title="Give it a tempo of its own" onClick={() => update(c.id, { bpm: time.bpmAt(c.bar) })}>
                same tempo
              </button>
            )}
            <SignatureSelect label="Time signature" value={c.signature ?? null} optional={c.bpm != null} onPick={(signature) => update(c.id, { signature })} />
            <button className="tempo-remove" title="Delete this change" aria-label={`Delete the change at bar ${grid.label(c.bar)}`} onClick={() => onChange(project.bpm, changes.filter((o) => o.id !== c.id))}>
              <X size={13} />
            </button>
          </div>
        ))}
        <button className="gitreq-btn" onClick={onAdd}>
          Add change
        </button>
      </div>
    </DialogShell>
  );
};
