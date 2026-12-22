import React, { useCallback, useRef, useState } from "react";
import { openDialog } from "../dialogs/dialogStore";
import { LaneMenu } from "../playlist/LaneMenu";
import type { TimeChange } from "../types";
import { signatureText, type SongGrid } from "./songTime";
import "./tempo.css";

const FREE = 256;

interface Props {
  bpm: number;
  changes: TimeChange[];
  grid: SongGrid;
  barPx: number;
  onChange: (changes: TimeChange[]) => void;
  onAdd: (place: number) => void;
}

const text = (c: { bpm?: number | null; signature?: TimeChange["signature"] }) =>
  [c.bpm != null ? `${Math.round(c.bpm * 100) / 100}` : null, c.signature ? signatureText(c.signature) : null].filter(Boolean).join(" · ");

/** Where the tempo and the time signature change, above the tracks. Drag a change to move it, click it to edit it. */
export const TempoLane: React.FC<Props> = ({ bpm, changes, grid, barPx, onChange, onAdd }) => {
  const [drag, setDrag] = useState<{ id: number; startX: number; from: number; bar: number; moved: boolean } | null>(null);
  // The click that ends a drag isn't one.
  const dragged = useRef(false);
  const [menu, setMenu] = useState<{ id: number; x: number; y: number } | null>(null);
  const closeMenu = useCallback(() => setMenu(null), []);
  const start = changes.find((c) => c.bar === 0);
  const placeAt = (e: React.PointerEvent, from: { startX: number; from: number }) => {
    const raw = from.from + (e.clientX - from.startX) / barPx;
    return Math.max(1 / 16, e.altKey ? Math.round(raw * FREE) / FREE : grid.round(Math.max(0, raw)) || grid.next(0));
  };
  const edit = () => void openDialog("tempo", { field: "changes" });

  return (
    <div className="pl-markers pl-tempo">
      <div className="pl-corner pl-markers-corner">Tempo</div>
      <div
        className="pl-markers-lane"
        title="Double-click to add a change of tempo or time signature"
        onDoubleClick={(e) => e.target === e.currentTarget && onAdd(grid.floor((e.clientX - e.currentTarget.getBoundingClientRect().left) / barPx))}
      >
        <button className="pl-change" style={{ left: 0 }} title="The song starts like this · click to edit" onClick={() => void openDialog("tempo", { field: "start" })}>
          {text({ bpm, signature: start?.signature })}
        </button>
        {changes
          .filter((c) => c.bar > 0)
          .map((c) => {
            const bar = drag?.id === c.id ? drag.bar : c.bar;
            return (
              <button
                key={c.id}
                className={`pl-change ${drag?.id === c.id && drag.moved ? "moving" : ""}`}
                style={{ left: bar * barPx }}
                title={`${text(c)} from bar ${grid.label(bar)} · click to edit, drag to move, Alt for an exact spot`}
                onPointerDown={(e) => {
                  if (e.button !== 0) return;
                  e.currentTarget.setPointerCapture(e.pointerId);
                  dragged.current = false;
                  setDrag({ id: c.id, startX: e.clientX, from: c.bar, bar: c.bar, moved: false });
                }}
                onPointerMove={(e) => {
                  if (drag?.id !== c.id) return;
                  const dx = e.clientX - drag.startX;
                  if (!drag.moved && Math.abs(dx) < 4) return;
                  dragged.current = true;
                  setDrag({ ...drag, moved: true, bar: placeAt(e, drag) });
                }}
                onPointerUp={(e) => {
                  if (!drag) return;
                  const bar = placeAt(e, drag);
                  setDrag(null);
                  // One change for a place: it takes over the one it is dropped on.
                  if (dragged.current && bar !== drag.from) onChange(changes.filter((o) => o.id === c.id || o.bar !== bar).map((o) => (o.id === c.id ? { ...o, bar } : o)));
                }}
                onPointerCancel={() => setDrag(null)}
                onClick={() => !dragged.current && edit()}
                onContextMenu={(e) => {
                  e.preventDefault();
                  e.stopPropagation();
                  setMenu({ id: c.id, x: e.clientX, y: e.clientY });
                }}
              >
                {text(c)}
              </button>
            );
          })}
      </div>
      {menu && (
        <LaneMenu
          x={menu.x}
          y={menu.y}
          onClose={closeMenu}
          items={[
            { label: "Edit…", run: edit },
            { label: "Delete", danger: true, run: () => onChange(changes.filter((c) => c.id !== menu.id)) },
          ]}
        />
      )}
    </div>
  );
};
