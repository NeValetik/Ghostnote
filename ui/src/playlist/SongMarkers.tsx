import React, { useCallback, useState } from "react";
import { RenameField } from "../components/PatternMenu";
import type { SongGrid } from "../tempo/songTime";
import type { SongMarker } from "../types";
import { LaneMenu } from "./LaneMenu";
import "./markers.css";

const PARTS = ["Intro", "Verse", "Chorus", "Bridge", "Break", "Drop", "Outro"];

interface Props {
  markers: SongMarker[];
  barPx: number;
  grid: SongGrid;
  /** Where the last part ends, in bars. */
  songBars: number;
  /** The marker whose name is being typed. */
  renaming: number | null;
  onRenaming: (id: number | null) => void;
  onChange: (markers: SongMarker[]) => void;
  onSeek: (bar: number) => void;
  onAdd: (bar: number) => void;
}

/** The named parts of the song, above the tracks. Click to play from one, drag to move it. */
export const SongMarkers: React.FC<Props> = ({ markers, barPx, grid, songBars, renaming, onRenaming, onChange, onSeek, onAdd }) => {
  const [drag, setDrag] = useState<{ id: number; startX: number; from: number; bar: number; moved: boolean } | null>(null);
  const [menu, setMenu] = useState<{ id: number; x: number; y: number } | null>(null);
  const shown = markers.map((m) => (drag?.id === m.id ? { ...m, bar: drag.bar } : m)).sort((a, b) => a.bar - b.bar);

  const rename = (id: number, name: string) => onChange(markers.map((m) => (m.id === id ? { ...m, name } : m)));
  const closeMenu = useCallback(() => setMenu(null), []);

  return (
    <div className="pl-markers">
      <div className="pl-corner pl-markers-corner">Parts</div>
      <div
        className="pl-markers-lane"
        title="Double-click to add a marker"
        onDoubleClick={(e) => e.target === e.currentTarget && onAdd(grid.floor((e.clientX - e.currentTarget.getBoundingClientRect().left) / barPx))}
      >
        {shown.map((m, i) => {
          const end = shown[i + 1]?.bar ?? Math.max(songBars, m.bar + 1);
          return (
            <div
              key={m.id}
              className={`pl-marker ${drag?.id === m.id && drag.moved ? "moving" : ""}`}
              style={{ left: m.bar * barPx, width: Math.max(6, (end - m.bar) * barPx - 1) }}
              title={`${m.name} · bar ${grid.label(m.bar)} · click to play from here, drag to move, double-click to rename`}
              onPointerDown={(e) => {
                if (e.button !== 0 || renaming === m.id) return;
                e.currentTarget.setPointerCapture(e.pointerId);
                setDrag({ id: m.id, startX: e.clientX, from: m.bar, bar: m.bar, moved: false });
              }}
              onPointerMove={(e) => {
                if (!drag || drag.id !== m.id) return;
                const dx = e.clientX - drag.startX;
                if (!drag.moved && Math.abs(dx) < 4) return;
                const raw = drag.from + dx / barPx;
                setDrag({ ...drag, moved: true, bar: Math.max(0, e.altKey ? Math.round(raw * 16) / 16 : grid.round(Math.max(0, raw))) });
              }}
              onPointerUp={() => {
                if (!drag) return;
                setDrag(null);
                if (!drag.moved) onSeek(m.bar);
                // One marker for a place: it takes over the one it is dropped on.
                else if (drag.bar !== drag.from) onChange(markers.filter((o) => o.id === m.id || o.bar !== drag.bar).map((o) => (o.id === m.id ? { ...o, bar: drag.bar } : o)));
              }}
              onPointerCancel={() => setDrag(null)}
              onDoubleClick={() => onRenaming(m.id)}
              onContextMenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
                setMenu({ id: m.id, x: e.clientX, y: e.clientY });
              }}
            >
              {renaming === m.id ? (
                <RenameField
                  name={m.name}
                  onDone={(name) => {
                    onRenaming(null);
                    if (name?.trim() && name.trim() !== m.name) rename(m.id, name.trim());
                  }}
                />
              ) : (
                <span>{m.name}</span>
              )}
            </div>
          );
        })}
      </div>
      {menu && (
        <LaneMenu
          x={menu.x}
          y={menu.y}
          onClose={closeMenu}
          items={[
            ...PARTS.map((label) => ({ label, run: () => rename(menu.id, label) })),
            { label: "Rename…", run: () => onRenaming(menu.id) },
            { label: "Delete", danger: true, run: () => onChange(markers.filter((m) => m.id !== menu.id)) },
          ]}
        />
      )}
    </div>
  );
};
