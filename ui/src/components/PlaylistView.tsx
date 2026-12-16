import React, { useEffect, useRef, useState } from "react";
import {
  Pencil,
  Paintbrush,
  Eraser,
  VolumeX,
  Scissors,
  MousePointer2,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import type { Project, Telemetry } from "../types";
import { PatternShadow } from "./PatternShadow";
import { beginDrag, useDropTarget } from "../dnd";
import { isTypingTarget, usePaneFocus } from "../paneFocus";

interface PlaylistClip {
  id: number;
  track: number;
  bar: number;
  patternIndex: number;
  lengthBars: number;
  muted?: boolean;
}

interface PlaylistViewProps {
  project: Project;
  telemetryRef: React.MutableRefObject<Telemetry>;
  onSelectPattern: (idx: number) => void;
  onSwitchToPianoRoll: () => void;
  onSetHint: (text: string) => void;
}

type Tool = "draw" | "paint" | "delete" | "mute" | "slice" | "select";

const TOOLS: { id: Tool; label: string; hint: string; icon: React.ReactNode }[] = [
  { id: "draw", label: "Draw", hint: "Click to place · drag to move · drag the right edge to resize", icon: <Pencil size={13} /> },
  { id: "paint", label: "Paint", hint: "Drag across a track to paint clips", icon: <Paintbrush size={13} /> },
  { id: "delete", label: "Delete", hint: "Click or drag over clips to delete", icon: <Eraser size={13} /> },
  { id: "mute", label: "Mute", hint: "Click a clip to mute or unmute it", icon: <VolumeX size={13} /> },
  { id: "slice", label: "Slice", hint: "Click inside a clip to split it at that bar", icon: <Scissors size={13} /> },
  { id: "select", label: "Select", hint: "Click to select · Shift adds · drag to move · Delete removes", icon: <MousePointer2 size={13} /> },
];

const TOTAL_TRACKS = 8;
const TOTAL_BARS = 32;
const HEADER_W = 80;
const ROW_H = 50;
const ZOOM_MIN = 16;
const ZOOM_MAX = 128;

type Drag =
  | { type: "move"; startX: number; startY: number; origin: Map<number, { bar: number; track: number }> }
  | { type: "resize"; clipId: number; startX: number; startLen: number }
  | { type: "paint"; track: number }
  | { type: "erase" };

export const PlaylistView: React.FC<PlaylistViewProps> = ({
  project,
  telemetryRef,
  onSelectPattern,
  onSwitchToPianoRoll,
  onSetHint,
}) => {
  const [clips, setClips] = useState<PlaylistClip[]>([
    { id: 1, track: 0, bar: 0, patternIndex: 0, lengthBars: 2 },
    { id: 2, track: 0, bar: 2, patternIndex: 0, lengthBars: 2 },
    { id: 3, track: 1, bar: 4, patternIndex: 1, lengthBars: 2 },
  ]);
  const [mutedTracks, setMutedTracks] = useState<Set<number>>(new Set());
  const [tool, setTool] = useState<Tool>("draw");
  const [clipLen, setClipLen] = useState<number | "auto">("auto");
  const [barPx, setBarPx] = useState(44);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const pane = usePaneFocus("playlist");
  const [hover, setHover] = useState<{ track: number; bar: number } | null>(null);

  const playheadRef = useRef<HTMLDivElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const nextIdRef = useRef(10);
  const dragRef = useRef<Drag | null>(null);
  const clipsRef = useRef(clips);
  clipsRef.current = clips;

  // Playhead
  useEffect(() => {
    let raf = 0;
    const tick = () => {
      const t = telemetryRef.current;
      const ph = playheadRef.current;
      if (ph) {
        const barPos = (t.playhead_step / 16) % TOTAL_BARS;
        ph.style.transform = `translateX(${barPos * barPx}px)`;
        ph.classList.toggle("playing", t.is_playing);
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [telemetryRef, barPx]);

  // While focused: Ctrl+A selects every clip, Delete / Ctrl+Delete removes the selection,
  // Escape clears it.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (isTypingTarget(e) || !pane.focusedRef.current) return;
      if ((e.ctrlKey || e.metaKey) && e.code === "KeyA") {
        e.preventDefault();
        setSelected(new Set(clipsRef.current.map((c) => c.id)));
        if (clipsRef.current.length > 0) onSetHint(`${clipsRef.current.length} clips selected · Delete removes them`);
        return;
      }
      if ((e.key === "Delete" || e.key === "Backspace") && selected.size > 0) {
        e.preventDefault();
        setClips((prev) => prev.filter((c) => !selected.has(c.id)));
        setSelected(new Set());
      } else if (e.key === "Escape") {
        setSelected(new Set());
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selected, pane.focusedRef, onSetHint]);

  // End any drag on release, wherever the pointer is.
  useEffect(() => {
    const up = () => {
      dragRef.current = null;
    };
    window.addEventListener("pointerup", up);
    return () => window.removeEventListener("pointerup", up);
  }, []);

  const activePatternBars = Math.max(
    1,
    Math.ceil((project.patterns[project.active_pattern]?.num_steps ?? 16) / 16)
  );
  const newClipLen = clipLen === "auto" ? activePatternBars : clipLen;

  const lenFor = (patternIndex: number) =>
    clipLen === "auto"
      ? Math.max(1, Math.ceil((project.patterns[patternIndex]?.num_steps ?? 16) / 16))
      : clipLen;

  // Patterns dragged from the list (or the browser) land on the bar and track under the pointer.
  const [dropAt, setDropAt] = useState<{ track: number; bar: number; patternIndex: number } | null>(null);
  const cellAt = (x: number, y: number) => {
    const el = document.elementFromPoint(x, y)?.closest("[data-track]") as HTMLElement | null;
    if (!el) return null;
    const track = Number(el.dataset.track);
    const bar = Math.floor((x - el.getBoundingClientRect().left) / barPx);
    return bar >= 0 && bar < TOTAL_BARS ? { track, bar } : null;
  };
  const dropRef = useDropTarget<HTMLDivElement>({
    accepts: ["pattern"],
    onOver: ({ payload, clientX, clientY }) => {
      if (payload.kind !== "pattern") return;
      const cell = cellAt(clientX, clientY);
      setDropAt((prev) =>
        cell && (prev?.track !== cell.track || prev?.bar !== cell.bar)
          ? { ...cell, patternIndex: payload.index }
          : cell
            ? prev
            : null
      );
    },
    onLeave: () => setDropAt(null),
    onDrop: ({ payload, clientX, clientY }) => {
      setDropAt(null);
      if (payload.kind !== "pattern") return;
      const cell = cellAt(clientX, clientY);
      if (!cell) return;
      if (placeClip(cell.track, cell.bar, payload.index)) {
        onSetHint(`Placed ${payload.name} on track ${cell.track + 1}, bar ${cell.bar + 1}`);
      } else {
        onSetHint("That spot is taken — drop on empty space");
      }
    },
  });

  const clipAt = (track: number, bar: number, list = clipsRef.current) =>
    list.find((c) => c.track === track && bar >= c.bar && bar < c.bar + c.lengthBars);

  const placeClip = (track: number, bar: number, patternIndex = project.active_pattern) => {
    if (bar < 0 || bar >= TOTAL_BARS || clipAt(track, bar)) return false;
    // Shorten the new clip if it would run into the next one on this track.
    const nextStart = clipsRef.current
      .filter((c) => c.track === track && c.bar > bar)
      .reduce((m, c) => Math.min(m, c.bar), TOTAL_BARS);
    const clip: PlaylistClip = {
      id: nextIdRef.current++,
      track,
      bar,
      patternIndex,
      lengthBars: Math.max(1, Math.min(lenFor(patternIndex), nextStart - bar)),
    };
    clipsRef.current = [...clipsRef.current, clip];
    setClips(clipsRef.current);
    return true;
  };

  const removeClip = (id: number) => {
    clipsRef.current = clipsRef.current.filter((c) => c.id !== id);
    setClips(clipsRef.current);
    setSelected((prev) => {
      if (!prev.has(id)) return prev;
      const next = new Set(prev);
      next.delete(id);
      return next;
    });
  };

  const laneBar = (e: React.PointerEvent, lane: HTMLElement) =>
    Math.floor((e.clientX - lane.getBoundingClientRect().left) / barPx);

  // --- Lane (empty space) interactions -------------------------------------
  const onLanePointerDown = (e: React.PointerEvent<HTMLDivElement>, track: number) => {
    if (e.button !== 0) return;
    const bar = laneBar(e, e.currentTarget);
    if (tool === "draw") {
      if (placeClip(track, bar)) {
        onSetHint(`Placed ${project.patterns[project.active_pattern]?.name} on track ${track + 1}, bar ${bar + 1}`);
      }
    } else if (tool === "paint") {
      placeClip(track, Math.floor(bar / newClipLen) * newClipLen);
      dragRef.current = { type: "paint", track };
    } else if (tool === "delete") {
      dragRef.current = { type: "erase" };
    } else if (tool === "select") {
      setSelected(new Set());
    }
  };

  const onLanePointerMove = (e: React.PointerEvent<HTMLDivElement>, track: number) => {
    const bar = laneBar(e, e.currentTarget);
    if (!hover || hover.track !== track || hover.bar !== bar) setHover({ track, bar });
    const drag = dragRef.current;
    if (drag?.type === "paint" && drag.track === track) {
      // Snap painted clips to the clip length so they tile without gaps.
      placeClip(track, Math.floor(bar / newClipLen) * newClipLen);
    }
  };

  // --- Clip interactions ---------------------------------------------------
  const onClipPointerDown = (e: React.PointerEvent<HTMLDivElement>, clip: PlaylistClip) => {
    e.stopPropagation();
    if (e.button !== 0) return; // right-click is handled by the context menu

    if (tool === "delete") {
      removeClip(clip.id);
      dragRef.current = { type: "erase" };
      return;
    }
    if (tool === "mute") {
      setClips((prev) => prev.map((c) => (c.id === clip.id ? { ...c, muted: !c.muted } : c)));
      return;
    }
    if (tool === "slice") {
      const rect = e.currentTarget.getBoundingClientRect();
      const cut = Math.round((e.clientX - rect.left) / barPx);
      if (cut > 0 && cut < clip.lengthBars) {
        const right: PlaylistClip = {
          ...clip,
          id: nextIdRef.current++,
          bar: clip.bar + cut,
          lengthBars: clip.lengthBars - cut,
        };
        setClips((prev) => [
          ...prev.map((c) => (c.id === clip.id ? { ...c, lengthBars: cut } : c)),
          right,
        ]);
        onSetHint(`Sliced at bar ${clip.bar + cut + 1}`);
      }
      return;
    }

    onSelectPattern(clip.patternIndex);

    // Right-edge grab resizes (draw/paint/select).
    const rect = e.currentTarget.getBoundingClientRect();
    if (e.clientX > rect.right - 7) {
      dragRef.current = { type: "resize", clipId: clip.id, startX: e.clientX, startLen: clip.lengthBars };
      return;
    }

    let moving = new Set<number>([clip.id]);
    if (tool === "select") {
      if (e.shiftKey) {
        const next = new Set(selected);
        if (next.has(clip.id)) next.delete(clip.id);
        else next.add(clip.id);
        setSelected(next);
        return;
      }
      moving = selected.has(clip.id) ? new Set(selected) : new Set([clip.id]);
      setSelected(moving);
    }
    const origin = new Map<number, { bar: number; track: number }>();
    for (const c of clipsRef.current) {
      if (moving.has(c.id)) origin.set(c.id, { bar: c.bar, track: c.track });
    }
    dragRef.current = { type: "move", startX: e.clientX, startY: e.clientY, origin };
  };

  const onClipPointerEnter = (clip: PlaylistClip) => {
    if (dragRef.current?.type === "erase") removeClip(clip.id);
  };

  // Move / resize follow the pointer anywhere over the grid.
  const onGridPointerMove = (e: React.PointerEvent) => {
    const drag = dragRef.current;
    if (!drag) return;
    if (drag.type === "move") {
      const dBar = Math.round((e.clientX - drag.startX) / barPx);
      const dTrack = Math.round((e.clientY - drag.startY) / ROW_H);
      setClips((prev) =>
        prev.map((c) => {
          const o = drag.origin.get(c.id);
          if (!o) return c;
          return {
            ...c,
            bar: Math.max(0, Math.min(TOTAL_BARS - c.lengthBars, o.bar + dBar)),
            track: Math.max(0, Math.min(TOTAL_TRACKS - 1, o.track + dTrack)),
          };
        })
      );
    } else if (drag.type === "resize") {
      const dBar = Math.round((e.clientX - drag.startX) / barPx);
      setClips((prev) =>
        prev.map((c) =>
          c.id === drag.clipId
            ? { ...c, lengthBars: Math.max(1, Math.min(TOTAL_BARS - c.bar, drag.startLen + dBar)) }
            : c
        )
      );
    }
  };

  const zoom = (factor: number) =>
    setBarPx((px) => Math.round(Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, px * factor))));

  // Ctrl+wheel zoom; native non-passive listener so the page itself doesn't zoom.
  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey) return;
      e.preventDefault();
      setBarPx((px) =>
        Math.round(Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, px * (e.deltaY < 0 ? 1.15 : 1 / 1.15))))
      );
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, []);

  const toggleTrackMute = (idx: number) => {
    setMutedTracks((prev) => {
      const next = new Set(prev);
      if (next.has(idx)) next.delete(idx);
      else next.add(idx);
      return next;
    });
  };

  const gridW = TOTAL_BARS * barPx;
  const ghostBar = hover
    ? tool === "paint"
      ? Math.floor(hover.bar / newClipLen) * newClipLen
      : hover.bar
    : 0;
  const showGhost =
    hover !== null && (tool === "draw" || tool === "paint") && !clipAt(hover.track, ghostBar, clips);

  return (
    <section className="pane playlist-window" {...pane.paneProps}>
      <div className="pane-head">
        <div className="pane-title-group">
          <span className="pane-title">Arrangement</span>
        </div>

        <div className="edit-toolbar">
          <div className="edit-tools">
            {TOOLS.map((t) => (
              <button
                key={t.id}
                className={`icon-btn sm ${tool === t.id ? "active" : ""}`}
                onClick={() => {
                  setTool(t.id);
                  onSetHint(`${t.label} — ${t.hint}`);
                }}
                title={`${t.label} — ${t.hint}`}
              >
                {t.icon}
              </button>
            ))}
          </div>

          <span className="tb-sep" />

          <span className="mini-lbl">LEN</span>
          <div className="seg">
            {(["auto", 1, 2, 4, 8] as const).map((len) => (
              <button
                key={len}
                className={clipLen === len ? "active" : ""}
                onClick={() => setClipLen(len)}
                title={len === "auto" ? "Match the pattern's length" : `${len} bar${len > 1 ? "s" : ""}`}
              >
                {len === "auto" ? "Auto" : len}
              </button>
            ))}
          </div>

          <span className="tb-sep" />

          <button className="icon-btn sm" onClick={() => zoom(1 / 1.25)} title="Zoom out (Ctrl+wheel)">
            <ZoomOut size={13} />
          </button>
          <button className="icon-btn sm" onClick={() => zoom(1.25)} title="Zoom in (Ctrl+wheel)">
            <ZoomIn size={13} />
          </button>
        </div>

        <div className="pane-controls">
          <div className="seg">
            <button className="active">Playlist</button>
            <button onClick={onSwitchToPianoRoll} title="Piano roll (F7)">
              Piano roll
            </button>
          </div>
        </div>
      </div>

      <div className="playlist-body">
        {/* Pattern picker */}
        <div className="playlist-picker">
          <div className="picker-list">
            {project.patterns.map((pat, idx) => (
              <button
                key={pat.name + idx}
                className={`picker-item ${idx === project.active_pattern ? "active" : ""}`}
                onPointerDown={(e) => beginDrag(e, { kind: "pattern", index: idx, name: pat.name })}
                onClick={() => onSelectPattern(idx)}
                title="Click to edit · drag onto the playlist to place it"
              >
                <span className="picker-bar" />
                <span className="picker-main">
                  <span className="picker-name">{pat.name}</span>
                  <PatternShadow pattern={pat} channels={project.channels} className="picker-shadow" />
                </span>
              </button>
            ))}
          </div>
        </div>

        {/* Timeline: scrolls both ways; ruler sticks to the top, track headers to the left */}
        <div
          className={`pl-scroll tool-${tool}`}
          ref={(el) => {
            scrollRef.current = el;
            dropRef.current = el;
          }}
          onPointerMove={onGridPointerMove}
          onPointerLeave={() => setHover(null)}
          style={{ "--bar": `${barPx}px` } as React.CSSProperties}
        >
          <div className="pl-content" style={{ width: HEADER_W + gridW }}>
            <div className="pl-ruler">
              <div className="pl-corner" />
              {Array.from({ length: TOTAL_BARS }, (_, bar) => (
                <div
                  key={bar}
                  className={`ruler-bar-num ${bar % 4 === 0 ? "major" : ""}`}
                  style={{ width: barPx }}
                >
                  {barPx >= 24 || bar % 4 === 0 ? bar + 1 : ""}
                </div>
              ))}
            </div>

            <div className="playlist-rows">
              {Array.from({ length: TOTAL_TRACKS }, (_, trIdx) => {
                const muted = mutedTracks.has(trIdx);
                const rowClips = clips.filter((c) => c.track === trIdx);
                return (
                  <div key={trIdx} className={`pl-row ${muted ? "muted" : ""}`} style={{ height: ROW_H }}>
                    <div className="pl-track-header">
                      <span className="pl-track-name">Track {trIdx + 1}</span>
                      <button
                        className={`mute-led ${!muted ? "on" : "off"}`}
                        onClick={() => toggleTrackMute(trIdx)}
                        title={muted ? "Unmute track" : "Mute track"}
                      />
                    </div>

                    <div
                      className="pl-lane"
                      data-track={trIdx}
                      style={{ width: gridW }}
                      onPointerDown={(e) => onLanePointerDown(e, trIdx)}
                      onPointerMove={(e) => onLanePointerMove(e, trIdx)}
                    >
                      {dropAt && dropAt.track === trIdx && (
                        <div
                          className="pl-ghost pl-drop-ghost"
                          style={{
                            left: dropAt.bar * barPx,
                            width: Math.min(lenFor(dropAt.patternIndex), TOTAL_BARS - dropAt.bar) * barPx,
                          }}
                        >
                          {project.patterns[dropAt.patternIndex]?.name}
                        </div>
                      )}
                      {showGhost && hover.track === trIdx && (
                        <div
                          className="pl-ghost"
                          style={{
                            left: ghostBar * barPx,
                            width: Math.min(newClipLen, TOTAL_BARS - ghostBar) * barPx,
                          }}
                        />
                      )}

                      {rowClips.map((clip) => {
                        const pat = project.patterns[clip.patternIndex];
                        return (
                          <div
                            key={clip.id}
                            className={`pl-clip ${clip.muted ? "clip-muted" : ""} ${
                              selected.has(clip.id) ? "clip-selected" : ""
                            }`}
                            style={{ left: clip.bar * barPx, width: clip.lengthBars * barPx }}
                            onPointerDown={(e) => onClipPointerDown(e, clip)}
                            onPointerEnter={() => onClipPointerEnter(clip)}
                            onContextMenu={(e) => {
                              e.preventDefault();
                              removeClip(clip.id);
                            }}
                            title={`${pat?.name ?? "Pattern"} · right-click to delete`}
                          >
                            <div className="pl-clip-head">{pat?.name ?? "Pattern"}</div>
                            {pat && (
                              <PatternShadow
                                pattern={pat}
                                channels={project.channels}
                                lengthSteps={clip.lengthBars * 16}
                                className="pl-clip-shadow"
                              />
                            )}
                            <span className="pl-clip-resize" />
                          </div>
                        );
                      })}
                    </div>
                  </div>
                );
              })}

              <div className="pl-playhead-overlay" style={{ left: HEADER_W, width: gridW }}>
                <div className="pl-playhead-line" ref={playheadRef} />
              </div>
            </div>
          </div>
        </div>
      </div>
    </section>
  );
};
