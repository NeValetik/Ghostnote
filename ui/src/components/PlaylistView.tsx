import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useOsFileDrop, fileName } from "../osDrop";
import { AutomationClipBox, AutomationEditor, AutomationPicker } from "./AutomationLayer";
import { targetLabel, targetParts } from "../automation";
import { playlistBars, playlistTracks } from "../playlistSize";
import {
  Play,
  Pause,
  Pencil,
  Paintbrush,
  Eraser,
  Flag,
  Timer,
  VolumeX,
  Scissors,
  MousePointer2,
  ZoomIn,
  ZoomOut,
  Maximize2,
  Minimize2,
  Activity,
  AudioLines,
  LayoutGrid,
  Circle,
} from "lucide-react";
import { patternLoopSteps, type ArrangementClip, type AutomationClip, type AutomationTarget, type PluginDescriptor, type Project, type SongMarker, type Telemetry, type TimeChange } from "../types";
import { PatternShadow } from "./PatternShadow";
import { AudioThumb, ClipWaveform, audioClipPath, audioClipSound } from "./ClipWaveform";
import { usePopup } from "../actions/popups";
import { ConfirmDelete, PatternMenu, RenameField } from "./PatternMenu";
import { beginDrag, useDropTarget } from "../dnd";
import { isTypingTarget, usePaneFocus } from "../paneFocus";
import type { Recorder } from "../recorder";
import { LiveClip, RecordBar } from "./RecordLane";
import { Splitter } from "../dock/Splitter";
import { getSetting } from "../settings/settings";
import { SongMarkers } from "../playlist/SongMarkers";
import { LoopEdges, pressedEdge, SongOverview, type MarkPhase, type SongRange } from "../playlist/SongOverview";
import { PlayheadTrail } from "../playlist/playheadTrail";
import { TempoLane } from "../tempo/TempoLane";
import { songGrid, songTime, type SongGrid } from "../tempo/songTime";
import { openDialog } from "../dialogs/dialogStore";
import { ClipFades } from "../playlist/ClipFades";
import { MIN_CLIP, clampFades, crossfade, setFade, type EdgeStart, type FadeSide } from "../playlist/fades";

interface PlaylistClip {
  id: number;
  track: number;
  bar: number;
  patternIndex: number;
  lengthBars: number;
  /** How far into the sound the clip starts, in bars (cropped from the left). */
  offsetBars: number;
  /** Fades at its ends, in bars. Only sounds have them. */
  fadeIn: number;
  fadeOut: number;
  muted?: boolean;
}

interface PlaylistViewProps {
  project: Project;
  telemetryRef: React.MutableRefObject<Telemetry>;
  isPlayingSong?: boolean;
  onTogglePlaySong?: () => void;
  isExpanded?: boolean;
  onToggleExpand?: () => void;
  onSelectPattern: (idx: number) => void;
  onRenamePattern: (idx: number, name: string) => void;
  onDeletePattern: (idx: number) => void;
  onSetHint: (text: string) => void;
  /** The playlist changed (debounced); the app stores it in the project. */
  onArrangementChange: (clips: ArrangementClip[], mutedTracks: number[]) => void;
  /** Ruler click: play the song from this step. */
  onSeek: (step: number) => void;
  /** The part of the song that repeats, in bars. */
  songLoop: SongRange | null;
  /** Plays that part over and over; null is the whole song. */
  onLoopSong: (range: SongRange | null, resized?: boolean) => void;
  /** Audio sample dropped directly from Browser Packs onto a track & bar. */
  onDropSample?: (path: string, name: string, track: number, bar: number) => void;
  /** Built-in sound/plugin dropped from Browser Packs onto a track & bar. */
  onDropPlugin?: (pluginId: string, name: string, track: number, bar: number) => void;
  /** Automation curves on the playlist, and the plugin list for labelling their targets. */
  automation?: AutomationClip[];
  plugins?: PluginDescriptor[];
  onAutomationChange?: (clips: AutomationClip[]) => void;
  onMarkersChange: (markers: SongMarker[]) => void;
  onTimeChangesChange: (changes: TimeChange[]) => void;
  /** Adds a change of tempo or signature and lets the user set it. */
  onAddTimeChange: (bar?: number) => void;
  /** The curve being edited (owned by the app so right-click menus elsewhere can open it). */
  editingAutomationId?: number | null;
  onEditAutomation?: (id: number | null) => void;
  /** Add a clip for a target at the first free spot; also used by the right-click menus. */
  onCreateAutomation?: (target: AutomationTarget) => void;
  recorder: Recorder;
}

const toUi = (c: ArrangementClip): PlaylistClip => ({
  id: c.id,
  track: c.track,
  bar: c.bar,
  patternIndex: c.pattern,
  lengthBars: c.length_bars,
  offsetBars: c.offset_bars ?? 0,
  fadeIn: c.fade_in_bars ?? 0,
  fadeOut: c.fade_out_bars ?? 0,
  muted: c.muted,
});
const toModel = (c: PlaylistClip): ArrangementClip => ({
  id: c.id,
  track: c.track,
  bar: c.bar,
  pattern: c.patternIndex,
  length_bars: c.lengthBars,
  offset_bars: c.offsetBars,
  fade_in_bars: c.fadeIn,
  fade_out_bars: c.fadeOut,
  muted: !!c.muted,
});

/** Sounds crop to the nearest 16th note; patterns resize by whole bars. */
const cropSnap = (bars: number, free: boolean) => (free ? Math.round(bars * 256) / 256 : Math.round(bars * 16) / 16);

/** Free (Alt) positions keep this resolution, in bars. */
const FREE_GRID = 1 / 256;
const freeRound = (bars: number) => Math.round(bars / FREE_GRID) * FREE_GRID;
/** Bar lines, stronger every fourth bar, and shading of every other four: for each signature its own. */
function gridLines(grid: SongGrid, end: number, barPx: number): React.CSSProperties {
  const layers = grid.parts
    .filter((p) => p.at < end)
    .flatMap((p) => {
      const px = p.len * barPx;
      const next = grid.parts[grid.parts.indexOf(p) + 1]?.at ?? end;
      const lines = (color: string, every: number) => `repeating-linear-gradient(to right, ${color} 0 1px, transparent 1px ${every * px}px)`;
      const shade = `repeating-linear-gradient(to right, transparent 0 ${4 * px}px, rgba(255, 255, 255, 0.012) ${4 * px}px ${8 * px}px)`;
      const place = { at: `${p.at * barPx}px 0`, size: `${(Math.min(end, next) - p.at) * barPx}px 100%` };
      return [lines("rgba(255, 255, 255, 0.09)", 4), lines("rgba(255, 255, 255, 0.04)", 1), shade].map((image) => ({ image, ...place }));
    });
  return {
    backgroundImage: layers.map((l) => l.image).join(", "),
    backgroundPosition: layers.map((l) => l.at).join(", "),
    backgroundSize: layers.map((l) => l.size).join(", "),
    backgroundRepeat: "no-repeat",
  };
}

type Tool = "draw" | "paint" | "delete" | "mute" | "slice" | "select";

const TOOLS: { id: Tool; label: string; hint: string; icon: React.ReactNode }[] = [
  { id: "draw", label: "Draw", hint: "Click to place · Shift+click to select · drag to move · drag the right edge to resize", icon: <Pencil size={13} /> },
  { id: "paint", label: "Paint", hint: "Drag across a track to paint clips", icon: <Paintbrush size={13} /> },
  { id: "delete", label: "Delete", hint: "Click or drag over clips to delete", icon: <Eraser size={13} /> },
  { id: "mute", label: "Mute", hint: "Click a clip to mute or unmute it", icon: <VolumeX size={13} /> },
  { id: "slice", label: "Slice", hint: "Click inside a clip to split it at that bar", icon: <Scissors size={13} /> },
  { id: "select", label: "Select", hint: "Click to select · Shift adds · drag to move · Delete removes", icon: <MousePointer2 size={13} /> },
];

const HEADER_W = 92;
const ROW_H = 50;
/** The light behind the playhead at its longest, in pixels. */
const TRAIL_W = 220;
const ZOOM_MIN = 16;
const ZOOM_MAX = 128;

type Drag =
  | { type: "move"; startX: number; startY: number; origin: Map<number, { bar: number; track: number; offset: number }> }
  | { type: "resize"; clipId: number; startX: number; startLen: number; audio: boolean; maxLen: number; edge: EdgeStart<PlaylistClip> }
  | { type: "trim"; clipId: number; startX: number; bar: number; len: number; offset: number; minBar: number; edge: EdgeStart<PlaylistClip> }
  | { type: "fade"; clipId: number; side: FadeSide; startX: number; from: number }
  | { type: "paint"; track: number }
  | { type: "erase" };

/**
 * Where the pattern ends inside a clip: a line at every repeat, and a cut mark when the clip
 * is shorter than its pattern. Makes it obvious where a resize lands.
 */
const PatternEnds: React.FC<{ patternBars: number; clipBars: number; barPx: number }> = ({
  patternBars,
  clipBars,
  barPx,
}) => {
  if (patternBars <= 0) return null;
  const marks: number[] = [];
  for (let at = patternBars; at < clipBars - 1e-6 && marks.length < 256; at += patternBars) marks.push(at);
  return (
    <>
      {marks.map((at) => (
        <span key={at} className="pl-clip-loop" style={{ left: at * barPx }} />
      ))}
      {clipBars < patternBars - 1e-6 && <span className="pl-clip-cut" title="The pattern is cut off here" />}
    </>
  );
};

export const PlaylistView: React.FC<PlaylistViewProps> = ({
  project,
  telemetryRef,
  isPlayingSong,
  onTogglePlaySong,
  isExpanded,
  onToggleExpand,
  onSelectPattern,
  onRenamePattern,
  onDeletePattern,
  onSetHint,
  onArrangementChange,
  onSeek,
  songLoop,
  onLoopSong,
  onDropSample,
  onDropPlugin,
  automation = [],
  plugins = [],
  onAutomationChange,
  onMarkersChange,
  onTimeChangesChange,
  onAddTimeChange,
  editingAutomationId,
  onEditAutomation,
  onCreateAutomation,
  recorder,
}) => {
  const [clips, setClips] = useState<PlaylistClip[]>(() => project.arrangement.map(toUi));
  // The pattern list: its right-click menu, the item being renamed, a delete waiting for a yes.
  const [patternMenu, setPatternMenu] = useState<{ idx: number; x: number; y: number } | null>(null);
  const [renaming, setRenaming] = useState<number | null>(null);
  const [deleting, setDeleting] = useState<number | null>(null);
  const closePatternMenu = React.useCallback(() => setPatternMenu(null), []);
  const cancelDelete = React.useCallback(() => setDeleting(null), []);
  const deletePattern = (idx: number) => {
    setDeleting(null);
    setSelected(new Set());
    onDeletePattern(idx);
  };
  const requestDelete = (idx: number) => {
    if (project.patterns.length <= 1) {
      onSetHint("A project needs at least one pattern");
    } else if (clips.some((c) => c.patternIndex === idx)) {
      setDeleting(idx);
    } else {
      deletePattern(idx);
    }
  };
  const [mutedTracks, setMutedTracks] = useState<Set<number>>(() => new Set(project.muted_tracks));
  const [tool, setTool] = useState<Tool>("draw");
  const [clipLen, setClipLen] = useState<number | "auto">("auto");
  const [barPx, setBarPx] = useState(44);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const pane = usePaneFocus("playlist");
  const [hover, setHover] = useState<{ track: number; bar: number } | null>(null);

  const playheadRef = useRef<HTMLDivElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const nextIdRef = useRef(Math.max(0, ...project.arrangement.map((c) => c.id)) + 1);
  const dragRef = useRef<Drag | null>(null);
  const clipsRef = useRef(clips);
  clipsRef.current = clips;

  // The grid is as big as the song needs. It doesn't shrink in the middle of a drag, which would
  // pull the view away from the pointer.
  const recording = recorder.phase === "count_in" || recorder.phase === "recording" || recorder.phase === "saving";
  // How far a running take reaches, a few bars ahead, so that the grid grows with it.
  const [liveEnd, setLiveEnd] = useState(0);
  const markers = project.markers ?? [];
  const timeChanges = project.time_changes ?? [];
  const grid = songGrid(project);
  const time = songTime(project);
  const fmtBar = (bar: number) => grid.label(bar);
  const songEnd = Math.max(recording ? liveEnd : 0, ...clips.map((c) => c.bar + c.lengthBars), ...automation.map((c) => c.bar + c.length_bars));
  const lastTrack = Math.max(recorder.armed ?? -1, recording ? recorder.track : -1, ...clips.map((c) => c.track), ...automation.map((c) => c.track));
  const sizeRef = useRef({ bars: 0, tracks: 0 });
  const least = dragRef.current ? sizeRef.current : { bars: 0, tracks: 0 };
  const neededBars = playlistBars(Math.max(songEnd, ...markers.map((m) => m.bar + 1), ...timeChanges.map((c) => c.bar + 1)));
  // Empty bars past those, while the user looks at them.
  const [roomBars, setRoomBars] = useState(0);
  const totalBars = Math.max(least.bars, roomBars, neededBars);
  const totalTracks = Math.max(least.tracks, playlistTracks(lastTrack));
  sizeRef.current = { bars: totalBars, tracks: totalTracks };

  // The project owns the arrangement. Local edits are sent up (debounced); a different
  // arrangement coming down (e.g. a project was opened) replaces the local one.
  const syncedRef = useRef(JSON.stringify([project.arrangement, project.muted_tracks]));
  useEffect(() => {
    const incoming = JSON.stringify([project.arrangement, project.muted_tracks]);
    if (incoming === syncedRef.current) return;
    syncedRef.current = incoming;
    setClips(project.arrangement.map(toUi));
    setMutedTracks(new Set(project.muted_tracks));
    nextIdRef.current = Math.max(nextIdRef.current, ...project.arrangement.map((c) => c.id + 1));
  }, [project.arrangement, project.muted_tracks]);

  const onChangeRef = useRef(onArrangementChange);
  onChangeRef.current = onArrangementChange;
  useEffect(() => {
    const arrangement = clips.map(toModel);
    const muted = [...mutedTracks].sort((a, b) => a - b);
    const outgoing = JSON.stringify([arrangement, muted]);
    if (outgoing === syncedRef.current) return;
    const t = window.setTimeout(() => {
      syncedRef.current = outgoing;
      onChangeRef.current(arrangement, muted);
    }, 120);
    return () => window.clearTimeout(t);
  }, [clips, mutedTracks]);

  // Playhead. While the song plays the view turns the page when the playhead leaves it, but not
  // when it was the user who scrolled away.
  useEffect(() => {
    let raf = 0;
    let wasVisible = false;
    let lastScroll = -1;
    const trail = new PlayheadTrail(TRAIL_W);
    const tick = () => {
      const t = telemetryRef.current;
      const ph = playheadRef.current;
      if (t.record === "recording" && t.playhead_step / 16 > sizeRef.current.bars - 6) {
        setLiveEnd(Math.ceil(t.playhead_step / 16) + 6);
      }
      if (ph) {
        const x = (t.playhead_step / 16) * barPx;
        ph.style.transform = `translateX(${x}px)`;
        (ph.firstElementChild as HTMLElement).style.transform = `scaleX(${trail.next(x, t.is_playing && t.song_mode) / TRAIL_W})`;
        const view = scrollRef.current;
        if (view) {
          const visible = x >= view.scrollLeft && x < view.scrollLeft + view.clientWidth - HEADER_W;
          if (getSetting("playlist.follow") && t.is_playing && t.song_mode && wasVisible && !visible && view.scrollLeft === lastScroll && !dragRef.current) {
            view.scrollLeft = Math.max(0, x - barPx);
          }
          wasVisible = visible;
          lastScroll = view.scrollLeft;
        }
        ph.classList.toggle("playing", t.is_playing && t.song_mode);
        // In pattern mode the playhead is a pattern position, not a song one.
        ph.classList.toggle("hidden", !t.song_mode);
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [telemetryRef, barPx]);

  // A recording begins where it can be seen.
  const laneView = React.useCallback(() => {
    const el = scrollRef.current;
    return { left: el?.scrollLeft ?? 0, width: (el?.clientWidth ?? 0) - HEADER_W };
  }, []);
  useEffect(() => {
    const el = scrollRef.current;
    if (!recording || !el) return;
    setLiveEnd(0);
    const x = (recorder.live.current.startStep / 16) * barPx;
    const { left, width } = laneView();
    if (x < left || x > left + width * 0.8) el.scrollLeft = Math.max(0, x - barPx);
    const top = recorder.track * ROW_H;
    if (top < el.scrollTop) el.scrollTop = top;
    else if (top + ROW_H * 3 > el.scrollTop + el.clientHeight) el.scrollTop = top + ROW_H * 3 - el.clientHeight;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [recording]);

  // Which pass of a repeated recording is heard, and choosing another.
  const passes = recorder.last?.clips ?? [];
  const heardPass = passes.length > 0 ? clips.find((c) => !c.muted && passes.some((p) => p.id === c.id))?.id ?? null : null;
  const choosePass = (id: number) => {
    const ids = new Set(passes.map((p) => p.id));
    setClips((prev) => prev.map((c) => (ids.has(c.id) ? { ...c, muted: c.id !== id } : c)));
    onSetHint(`Pass ${passes.length - passes.findIndex((p) => p.id === id)} is heard now · the others stay, muted`);
  };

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

  /** How long a new clip at `bar` is: whole bars of the signature there. */
  const lenFor = (patternIndex: number, bar: number) => {
    const one = grid.part(bar).len;
    if (clipLen !== "auto") return clipLen * one;
    return Math.max(1, Math.ceil(patternLoopSteps(project.patterns[patternIndex]) / 16 / one - 1e-6)) * one;
  };
  const tileAt = (bar: number) => grid.tile(bar, lenFor(project.active_pattern, bar));

  // Patterns or sounds dragged from the picker / browser land on the bar and track under the pointer.
  const [dropAt, setDropAt] = useState<{ track: number; bar: number; label: string; widthBars: number } | null>(null);
  // Drops snap to whole bars unless Alt is held. Drag events don't carry the key, so track it.
  const altRef = useRef(false);
  useEffect(() => {
    const read = (e: KeyboardEvent | PointerEvent) => {
      altRef.current = e.altKey;
    };
    const events = ["keydown", "keyup", "pointermove", "pointerup"] as const;
    events.forEach((type) => window.addEventListener(type, read, true));
    return () => events.forEach((type) => window.removeEventListener(type, read, true));
  }, []);
  const cellAt = (x: number, y: number) => {
    const el = document.elementFromPoint(x, y)?.closest("[data-track]") as HTMLElement | null;
    if (!el) return null;
    const track = Number(el.dataset.track);
    const raw = (x - el.getBoundingClientRect().left) / barPx;
    if (raw < 0) return null;
    const bar = altRef.current ? freeRound(raw) : grid.floor(raw);
    return bar < totalBars ? { track, bar } : null;
  };
  const dropRef = useDropTarget<HTMLDivElement>({
    accepts: ["pattern", "sample", "plugin"],
    onOver: ({ payload, clientX, clientY }) => {
      const cell = cellAt(clientX, clientY);
      if (!cell) {
        setDropAt(null);
        return;
      }
      const label =
        payload.kind === "pattern"
          ? project.patterns[payload.index]?.name ?? payload.name
          : payload.name.replace(/\.[^.]+$/, "").replace(/_/g, " ");
      const widthBars = payload.kind === "pattern" ? lenFor(payload.index, cell.bar) : grid.part(cell.bar).len;
      setDropAt((prev) =>
        prev?.track === cell.track && prev?.bar === cell.bar && prev?.label === label
          ? prev
          : { ...cell, label, widthBars }
      );
    },
    onLeave: () => setDropAt(null),
    onDrop: ({ payload, clientX, clientY }) => {
      setDropAt(null);
      const cell = cellAt(clientX, clientY);
      if (!cell) return;
      if (payload.kind === "pattern") {
        if (placeClip(cell.track, cell.bar, payload.index)) {
          onSetHint(`Placed ${payload.name} on track ${cell.track + 1}, bar ${fmtBar(cell.bar)}`);
        } else {
          onSetHint("That spot is taken — drop on empty space");
        }
      } else if (payload.kind === "sample") {
        if (clipAt(cell.track, cell.bar)) {
          onSetHint("That spot is taken — drop on empty space");
          return;
        }
        setSelected(new Set());
        onDropSample?.(payload.path, payload.name, cell.track, cell.bar);
      } else if (payload.kind === "plugin") {
        if (clipAt(cell.track, cell.bar)) {
          onSetHint("That spot is taken — drop on empty space");
          return;
        }
        setSelected(new Set());
        onDropPlugin?.(payload.pluginId, payload.name, cell.track, cell.bar);
      }
    },
  });

  // Automation clips: pick a target, then move, resize and edit the curve.
  const [renamingMarker, setRenamingMarker] = useState<number | null>(null);
  const addMarker = (at?: number) => {
    const t = telemetryRef.current;
    const after = markers.length > 0 ? grid.floor(markers[markers.length - 1].bar + 8) : 0;
    const bar = at ?? (t.song_mode ? grid.floor(t.playhead_step / 16) : after);
    const there = markers.find((m) => m.bar === bar);
    const id = there?.id ?? Math.max(0, ...markers.map((m) => m.id)) + 1;
    if (!there) onMarkersChange([...markers, { id, bar, name: `Part ${markers.length + 1}` }]);
    setRenamingMarker(id);
    onSetHint(`Song marker at bar ${fmtBar(bar)}: type its name`);
  };
  // The search asks for a marker the way it opens a menu.
  const [markerWanted, setMarkerWanted] = usePopup("song-marker");
  useEffect(() => {
    if (!markerWanted) return;
    setMarkerWanted(false);
    addMarker();
  });
  const [pickerOpen, setPickerOpen] = usePopup("automation");
  const autoBtnRef = useRef<HTMLButtonElement>(null);
  const editingAuto = editingAutomationId ?? null;
  const setEditingAuto = (update: number | null | ((cur: number | null) => number | null)) =>
    onEditAutomation?.(typeof update === "function" ? update(editingAuto) : update);
  const autoLabel = (c: AutomationClip) => targetLabel(c.target, project, plugins);
  const autoParts = (c: AutomationClip) => targetParts(c.target, project, plugins);
  const changeAuto = (next: AutomationClip) => onAutomationChange?.(automation.map((c) => (c.id === next.id ? next : c)));
  const removeAuto = (id: number) => {
    onAutomationChange?.(automation.filter((c) => c.id !== id));
    setEditingAuto((cur) => (cur === id ? null : cur));
  };
  const createAuto = (target: AutomationTarget) => {
    setPickerOpen(false);
    onCreateAutomation?.(target);
  };
  const editingClip = automation.find((c) => c.id === editingAuto) ?? null;

  // Audio files dragged in from the desktop land like an in-app sample: one per track, starting under the pointer.
  useOsFileDrop({
    onOver: ({ paths, x, y }) => {
      const cell = cellAt(x, y);
      if (!cell) return setDropAt(null);
      const label = fileName(paths[0]).replace(/\.[^.]+$/, "").replace(/_/g, " ");
      setDropAt((prev) =>
        prev?.track === cell.track && prev?.bar === cell.bar && prev?.label === label ? prev : { ...cell, label, widthBars: 1 },
      );
    },
    onLeave: () => setDropAt(null),
    onDrop: ({ paths, x, y }) => {
      setDropAt(null);
      const cell = cellAt(x, y);
      if (!cell) return;
      let placed = 0;
      paths.forEach((path, i) => {
        const track = cell.track + i;
        if (track >= totalTracks || clipAt(track, cell.bar)) return;
        setSelected(new Set());
        onDropSample?.(path, fileName(path), track, cell.bar);
        placed++;
      });
      if (placed < paths.length) onSetHint("Some files were skipped: that spot is taken or there are no more tracks");
    },
  });

  const clipAt = (track: number, bar: number, list = clipsRef.current) =>
    list.find((c) => c.track === track && bar >= c.bar && bar < c.bar + c.lengthBars);

  const placeClip = (track: number, bar: number, patternIndex = project.active_pattern) => {
    if (bar < 0 || bar >= totalBars || clipAt(track, bar)) return false;
    // Shorten the new clip if it would run into the next one on this track.
    const nextStart = clipsRef.current
      .filter((c) => c.track === track && c.bar > bar)
      .reduce((m, c) => Math.min(m, c.bar), totalBars);
    const clip: PlaylistClip = {
      id: nextIdRef.current++,
      track,
      bar,
      patternIndex,
      offsetBars: 0,
      fadeIn: 0,
      fadeOut: 0,
      lengthBars: Math.max(Math.min(1, grid.part(bar).len), Math.min(lenFor(patternIndex, bar), nextStart - bar)),
    };
    clipsRef.current = [...clipsRef.current, clip];
    setClips(clipsRef.current);
    setSelected((prev) => (prev.size > 0 ? new Set() : prev));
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

  /** Bar under the pointer: whole bars, or free with Alt held. */
  const laneBar = (e: React.PointerEvent, lane: HTMLElement) => {
    const raw = (e.clientX - lane.getBoundingClientRect().left) / barPx;
    return e.altKey ? freeRound(raw) : grid.floor(raw);
  };

  // --- Lane (empty space) interactions -------------------------------------
  const onLanePointerDown = (e: React.PointerEvent<HTMLDivElement>, track: number) => {
    if (e.button === 2) {
      // Hold the right button and sweep over clips to delete them, as in FL Studio.
      dragRef.current = { type: "erase" };
      return;
    }
    if (e.button !== 0) return;
    const bar = laneBar(e, e.currentTarget);
    if (tool === "draw") {
      if (e.shiftKey) return;
      if (placeClip(track, bar)) {
        onSetHint(`Placed ${project.patterns[project.active_pattern]?.name} on track ${track + 1}, bar ${fmtBar(bar)}`);
      }
    } else if (tool === "paint") {
      placeClip(track, tileAt(bar));
      dragRef.current = { type: "paint", track };
    } else if (tool === "delete") {
      dragRef.current = { type: "erase" };
    } else if (tool === "select") {
      setSelected(new Set());
    }
  };

  const onLanePointerMove = (e: React.PointerEvent<HTMLDivElement>, track: number) => {
    if (dragRef.current?.type === "erase") {
      const raw = (e.clientX - e.currentTarget.getBoundingClientRect().left) / barPx;
      const hit = clipAt(track, raw);
      if (hit) removeClip(hit.id);
    }
    const bar = laneBar(e, e.currentTarget);
    if (!hover || hover.track !== track || hover.bar !== bar) setHover({ track, bar });
    if (e.altKey && dragRef.current?.type !== "paint") return;
    const drag = dragRef.current;
    if (drag?.type === "paint" && drag.track === track) {
      // Snap painted clips to the clip length so they tile without gaps.
      placeClip(track, tileAt(bar));
    }
  };

  // --- Clip interactions ---------------------------------------------------
  const onClipPointerDown = (e: React.PointerEvent<HTMLDivElement>, clip: PlaylistClip) => {
    e.stopPropagation();
    if (e.button === 2) {
      removeClip(clip.id);
      dragRef.current = { type: "erase" };
      return;
    }
    if (e.button !== 0) return;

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
      const raw = (e.clientX - rect.left) / barPx;
      // Whole bars from the clip start (16ths for a sound), or exactly here with Alt.
      const pat = project.patterns[clip.patternIndex];
      const audio = !!pat && audioClipPath(pat, project.channels) !== null;
      const cut = audio ? cropSnap(raw, e.altKey) : e.altKey ? freeRound(raw) : grid.plain ? Math.round(raw) : grid.round(clip.bar + raw) - clip.bar;
      if (cut > 0 && cut < clip.lengthBars) {
        const right: PlaylistClip = {
          ...clip,
          id: nextIdRef.current++,
          bar: clip.bar + cut,
          lengthBars: clip.lengthBars - cut,
          // The second half of a sound carries on from the cut instead of starting over.
          offsetBars: audio ? clip.offsetBars + cut : 0,
          fadeIn: 0,
        };
        setClips((prev) => [
          ...prev.map((c) => (c.id === clip.id ? clampFades({ ...c, lengthBars: cut, fadeOut: 0 }) : c)),
          clampFades(right),
        ]);
        onSetHint(`Sliced at bar ${fmtBar(clip.bar + cut)}`);
      }
      return;
    }

    onSelectPattern(clip.patternIndex);

    // Right-edge grab resizes (draw/paint/select); a sound also crops from its left edge.
    const rect = e.currentTarget.getBoundingClientRect();
    const pat = project.patterns[clip.patternIndex];
    const audio = !!pat && audioClipPath(pat, project.channels) !== null;
    const others = clipsRef.current.filter((c) => c.track === clip.track && c.id !== clip.id);
    // A sound may be pulled over the sound next to it, which crossfades the two.
    const isSound = (c: PlaylistClip | undefined): c is PlaylistClip => {
      const p = c && project.patterns[c.patternIndex];
      return audio && !!p && audioClipPath(p, project.channels) !== null;
    };
    if (e.clientX > rect.right - 7) {
      const after = others.filter((c) => c.bar > clip.bar).sort((a, b) => a.bar - b.bar);
      const next = isSound(after[0]) ? after[0] : null;
      const wall = next ? Math.min(next.bar + next.lengthBars - MIN_CLIP, after[1]?.bar ?? totalBars) : (after[0]?.bar ?? totalBars);
      const maxLen = Math.max(next ? next.bar : 0, wall) - clip.bar;
      const edge = { self: clip, neighbour: next };
      dragRef.current = { type: "resize", clipId: clip.id, startX: e.clientX, startLen: clip.lengthBars, audio, maxLen, edge };
      return;
    }
    if (audio && e.clientX < rect.left + 7) {
      const end = (c: PlaylistClip) => c.bar + c.lengthBars;
      const earlier = others.filter((c) => c.bar < clip.bar).sort((a, b) => end(b) - end(a));
      const last = isSound(earlier[0]) ? earlier[0] : null;
      const wall = last ? Math.max(last.bar + MIN_CLIP, earlier[1] ? end(earlier[1]) : 0) : earlier[0] ? end(earlier[0]) : 0;
      const minBar = last ? Math.min(end(last), wall) : wall;
      dragRef.current = {
        type: "trim",
        clipId: clip.id,
        startX: e.clientX,
        bar: clip.bar,
        len: clip.lengthBars,
        offset: clip.offsetBars,
        minBar,
        edge: { self: clip, neighbour: last },
      };
      return;
    }

    let moving = new Set<number>([clip.id]);
    // The pen selects with Shift, and drags a selection it is grabbed by.
    const selecting = tool === "select" || (tool === "draw" && (e.shiftKey || selected.has(clip.id)));
    if (tool === "draw" && !selecting && selected.size > 0) setSelected(new Set());
    if (selecting) {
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
    const origin = new Map<number, { bar: number; track: number; offset: number }>();
    for (const c of clipsRef.current) {
      if (moving.has(c.id)) origin.set(c.id, { bar: c.bar, track: c.track, offset: c.offsetBars });
    }
    dragRef.current = { type: "move", startX: e.clientX, startY: e.clientY, origin };
  };

  const grabFade = (e: React.PointerEvent, clip: PlaylistClip, side: FadeSide) => {
    // Other tools and the right button do to the handle what they do to the clip.
    if (e.button !== 0 || !["draw", "paint", "select"].includes(tool)) return;
    e.stopPropagation();
    dragRef.current = { type: "fade", clipId: clip.id, side, startX: e.clientX, from: side === "in" ? clip.fadeIn : clip.fadeOut };
  };

  const onClipPointerEnter = (clip: PlaylistClip) => {
    if (dragRef.current?.type === "erase") removeClip(clip.id);
  };

  /** A pattern clip's length in whole bars, at least one. */
  const wholeBars = (bar: number, raw: number) =>
    grid.plain ? Math.max(1, Math.round(raw)) : Math.max(grid.next(bar), grid.round(bar + Math.max(0, raw))) - bar;

  /** A recording cropped from the left still starts at the same moment of it after a move to another tempo. */
  const offsetAt = (c: PlaylistClip, from: { bar: number; offset: number }, bar: number) => {
    const pat = project.patterns[c.patternIndex];
    if (from.offset <= 0 || time.constant || !pat || audioClipSound(pat, project.channels, project.bpm)?.follows !== false) return from.offset;
    const skipped = time.secs(from.bar) - time.secs(from.bar - from.offset);
    return Math.max(0, bar - time.place(time.secs(bar) - skipped));
  };

  const fadeSeconds = (id: number, side: FadeSide, bars: number) => {
    const clip = clipsRef.current.find((c) => c.id === id);
    if (!clip) return 0;
    const end = clip.bar + clip.lengthBars;
    return side === "in" ? time.secs(clip.bar + bars) - time.secs(clip.bar) : time.secs(end) - time.secs(end - bars);
  };

  // Move / resize follow the pointer anywhere over the grid.
  const onGridPointerMove = (e: React.PointerEvent) => {
    const drag = dragRef.current;
    if (!drag) return;
    // Positions snap to whole bars; hold Alt to place freely.
    const free = e.altKey;
    if (drag.type === "move") {
      const raw = (e.clientX - drag.startX) / barPx;
      const dTrack = Math.round((e.clientY - drag.startY) / ROW_H);
      setClips((prev) =>
        prev.map((c) => {
          const o = drag.origin.get(c.id);
          if (!o) return c;
          const to = Math.max(0, o.bar + raw);
          const bar = Math.max(0, Math.min(totalBars - c.lengthBars, free ? freeRound(to) : grid.round(to)));
          return {
            ...c,
            bar,
            offsetBars: offsetAt(c, o, bar),
            track: Math.max(0, Math.min(totalTracks - 1, o.track + dTrack)),
          };
        })
      );
    } else if (drag.type === "resize") {
      const raw = drag.startLen + (e.clientX - drag.startX) / barPx;
      const len = drag.audio
        ? Math.min(drag.maxLen, Math.max(1 / 16, cropSnap(raw, free)))
        : free ? Math.max(1 / 16, freeRound(raw)) : wholeBars(drag.edge.self.bar, raw);
      setClips((prev) => {
        const next = prev.map((c) => (c.id === drag.clipId ? { ...c, lengthBars: Math.min(totalBars - c.bar, len) } : c));
        return drag.audio ? crossfade(next, drag.edge, "out") : next;
      });
    } else if (drag.type === "trim") {
      // The sound stays put on the timeline: the clip's start and its offset move together.
      const raw = cropSnap((e.clientX - drag.startX) / barPx, free);
      const least = Math.max(-drag.offset, drag.minBar - drag.bar);
      const d = Math.min(Math.max(raw, least), Math.max(least, drag.len - 1 / 16));
      setClips((prev) =>
        crossfade(
          prev.map((c) => (c.id === drag.clipId ? { ...c, bar: drag.bar + d, lengthBars: drag.len - d, offsetBars: drag.offset + d } : c)),
          drag.edge,
          "in",
        )
      );
    } else if (drag.type === "fade") {
      const moved = ((e.clientX - drag.startX) / barPx) * (drag.side === "in" ? 1 : -1);
      const grid = free ? 256 : 64;
      const bars = Math.round((drag.from + moved) * grid) / grid;
      setClips((prev) => prev.map((c) => (c.id === drag.clipId ? setFade(c, drag.side, bars) : c)));
      onSetHint(`Fade ${drag.side}: ${fadeSeconds(drag.clipId, drag.side, Math.max(0, bars)).toFixed(2)} s`);
    }
  };

  const zoom = (factor: number) =>
    setBarPx((px) => Math.round(Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, px * factor))));

  // Ctrl+wheel zoom; native non-passive listener so the page itself doesn't zoom.
  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey) {
        // Sideways past the end: the grid goes on.
        const by = e.shiftKey ? e.deltaY || e.deltaX : e.deltaX;
        if (by <= 0 || el.scrollLeft + el.clientWidth < el.scrollWidth - 1) return;
        e.preventDefault();
        const px = parseFloat(el.style.getPropertyValue("--bar"));
        goToBarRef.current((el.scrollLeft + by) / px, true);
        return;
      }
      e.preventDefault();
      setBarPx((px) =>
        Math.round(Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, px * (e.deltaY < 0 ? 1.15 : 1 / 1.15))))
      );
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, []);

  // The bar to scroll to once the grid has its new width, after a zoom or when it grew.
  const nextLeftRef = useRef<number | null>(null);
  /** Scrolls to a bar. With `grow` the grid gets longer when that is past its end. */
  const goToBar = (leftBar: number, grow: boolean) => {
    const el = scrollRef.current;
    if (!el) return;
    const end = leftBar + (el.clientWidth - HEADER_W) / barPx;
    if (grow && end > totalBars) {
      nextLeftRef.current = leftBar;
      setRoomBars(Math.ceil(end / 16) * 16);
    } else {
      el.scrollLeft = leftBar * barPx;
    }
  };
  const goToBarRef = useRef(goToBar);
  goToBarRef.current = goToBar;
  // Bars that were added and are out of view again go, but not under the pointer.
  const heldRef = useRef(false);
  const dropRoom = () => {
    const el = scrollRef.current;
    if (!el || heldRef.current || dragRef.current) return;
    const end = (el.scrollLeft + el.clientWidth - HEADER_W) / barPx;
    const room = end > neededBars ? Math.ceil(end / 16 - 0.01) * 16 : 0;
    if (room < roomBars) setRoomBars(room);
  };
  const dropRoomRef = useRef(dropRoom);
  dropRoomRef.current = dropRoom;
  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    let timer = 0;
    const onScroll = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => dropRoomRef.current(), 400);
    };
    el.addEventListener("scroll", onScroll);
    return () => {
      window.clearTimeout(timer);
      el.removeEventListener("scroll", onScroll);
    };
  }, []);

  const zoomTo = (px: number, leftBar: number) => {
    nextLeftRef.current = leftBar;
    if (px === barPx && scrollRef.current) scrollRef.current.scrollLeft = leftBar * px;
    setBarPx(px);
  };
  useLayoutEffect(() => {
    if (nextLeftRef.current !== null && scrollRef.current) scrollRef.current.scrollLeft = nextLeftRef.current * barPx;
    nextLeftRef.current = null;
  }, [barPx, totalBars]);

  // Where the song ends, as the engine sees it.
  const heardEnd = clips.reduce((m, c) => (c.muted || mutedTracks.has(c.track) ? m : Math.max(m, c.bar + c.lengthBars)), 0);

  // Dragging with the right button marks a part of the song, which then repeats. It takes in every
  // bar it touches, or with Alt just what was dragged over. A right click alone clears it.
  // Dragging an edge with the left button moves that edge to the nearest bar line.
  const [marking, setMarking] = useState<SongRange | null>(null);
  const markRef = useRef<{ anchor: number; pressed: number; resize: boolean; range: SongRange | null } | null>(null);
  const fmtRange = ({ from, to }: SongRange) => {
    if (grid.floor(from) !== from || grid.floor(to) !== to) return `bar ${fmtBar(from)} to ${fmtBar(to)}`;
    const [first, last] = [grid.index(from) + 1, grid.index(to)];
    return first === last ? `bar ${first}` : `bars ${first} to ${last}`;
  };
  const mark = (phase: MarkPhase, bar: number, exact: boolean) => {
    if (phase === "start") {
      markRef.current = { anchor: bar, pressed: bar, resize: false, range: null };
      return;
    }
    if (phase === "from" || phase === "to") {
      // The other edge stays where it is.
      if (songLoop) markRef.current = { anchor: phase === "from" ? songLoop.to : songLoop.from, pressed: bar, resize: true, range: null };
      return;
    }
    const m = markRef.current;
    if (!m) return;
    if (phase === "move") {
      // A shaky click is still a click.
      if (!m.range && Math.abs(bar - m.pressed) * barPx < 4) return;
      const at = m.resize && !exact ? grid.round(bar) : bar;
      const [a, b] = [Math.min(m.anchor, at), Math.max(m.anchor, at)];
      if (m.resize && b - a < 1 / 16) return;
      m.range = exact || m.resize ? { from: a, to: Math.max(b, a + 1 / 16) } : { from: grid.floor(a), to: grid.next(b) };
      setMarking(m.range);
      onSetHint(`Repeat ${fmtRange(m.range)}`);
      return;
    }
    markRef.current = null;
    setMarking(null);
    if (!m.range) {
      if (songLoop && !m.resize) onLoopSong(null);
    } else if (m.range.from >= heardEnd - 1 / 16) {
      onSetHint("Nothing plays there yet: mark a part with clips in it");
    } else {
      onLoopSong(m.range, m.resize);
      onSetHint(`Repeating ${fmtRange(m.range)} · right-click the bar numbers to stop repeating`);
    }
  };
  const loop = marking ?? songLoop;

  /** The bar under the pointer on the ruler; negative over the track names. */
  const rulerBar = (e: React.PointerEvent) => {
    const el = scrollRef.current;
    if (!el) return -1;
    const x = e.clientX - el.getBoundingClientRect().left - HEADER_W;
    return x < 0 ? -1 : (x + el.scrollLeft) / barPx;
  };
  // Dragging along the ruler takes the playhead with it: once a frame, to what the pointer is at then.
  const scrubRef = useRef<{ bar: number; frame: number } | null>(null);
  const scrub = (e: React.PointerEvent) => {
    const s = scrubRef.current;
    const el = scrollRef.current;
    if (!s || !el) return;
    const last = (el.scrollLeft + el.clientWidth - HEADER_W) / barPx;
    // A position past the end would start over.
    const end = heardEnd > 0 ? heardEnd - FREE_GRID : totalBars;
    const raw = Math.min(last, end, Math.max(el.scrollLeft / barPx, rulerBar(e)));
    const bar = e.shiftKey ? grid.floor(raw) : raw;
    if (bar === s.bar) return;
    s.bar = bar;
    if (s.frame) return;
    s.frame = requestAnimationFrame(() => {
      s.frame = 0;
      onSeek(s.bar * 16);
      onSetHint(`Song position: bar ${fmtBar(s.bar)}`);
    });
  };

  const toggleTrackMute = (idx: number) => {
    setMutedTracks((prev) => {
      const next = new Set(prev);
      if (next.has(idx)) next.delete(idx);
      else next.add(idx);
      return next;
    });
  };

  const gridW = totalBars * barPx;
  const ghostBar = hover ? (tool === "paint" ? tileAt(hover.bar) : hover.bar) : 0;
  const lanes = grid.plain ? undefined : gridLines(grid, totalBars, barPx);
  const showGhost =
    hover !== null && (tool === "draw" || tool === "paint") && !clipAt(hover.track, ghostBar, clips);

  return (
    <section className="pane playlist-window" {...pane.paneProps}>
      <div className="pane-head">
        <div className="pane-title-group">
          <span className="pane-title">Composition</span>
        </div>

        <div className="edit-toolbar">
          {onTogglePlaySong && (
            <>
              <button
                className={`icon-btn sm ${isPlayingSong ? "active" : ""}`}
                onClick={onTogglePlaySong}
                title={isPlayingSong ? "Pause composition" : "Play composition"}
              >
                {isPlayingSong ? <Pause size={12} fill="currentColor" /> : <Play size={12} fill="currentColor" />}
              </button>
              <span className="tb-sep" />
            </>
          )}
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

          <span className="tb-sep" />
          <button className="icon-btn sm" onClick={() => addMarker()} title="Name a part of the song: Intro, Verse, Chorus…" aria-label="Add song marker">
            <Flag size={13} />
          </button>
          <button className="icon-btn sm" onClick={() => void openDialog("tempo")} title="Tempo and time signature, and where they change" aria-label="Tempo and time signature">
            <Timer size={13} />
          </button>

          {onAutomationChange && (
            <>
              <div className="auto-picker-wrap">
                <button
                  ref={autoBtnRef}
                  className={`icon-btn sm ${pickerOpen ? "active" : ""}`}
                  onClick={() => setPickerOpen((v) => !v)}
                  title="Add an automation clip: move a volume, pan or knob over time"
                  aria-haspopup="menu"
                  aria-expanded={pickerOpen}
                >
                  <Activity size={13} />
                </button>
                {pickerOpen && (
                  <AutomationPicker anchor={autoBtnRef.current} project={project} plugins={plugins} onPick={createAuto} onClose={() => setPickerOpen(false)} />
                )}
              </div>
            </>
          )}
        </div>

        {onToggleExpand && (
          <div className="pane-controls">
            <button
              className={`icon-btn sm ${isExpanded ? "active" : ""}`}
              onClick={onToggleExpand}
              title={isExpanded ? "Restore split view (Esc)" : "Expand fullscreen"}
            >
              {isExpanded ? <Minimize2 size={13} /> : <Maximize2 size={13} />}
            </button>
          </div>
        )}
      </div>

      <div className="playlist-body">
        {/* Pattern picker */}
        <div className="playlist-picker">
          <div className="picker-list">
            {project.patterns.map((pat, idx) => {
              const audioPath = audioClipPath(pat, project.channels);
              const shadow = <PatternShadow pattern={pat} channels={project.channels} className="picker-shadow" />;
              if (renaming === idx) {
                return (
                  <div key={`rename${idx}`} className={`picker-item ${audioPath ? "audio" : ""} active`}>
                    <RenameField
                      name={pat.name}
                      onDone={(name) => {
                        setRenaming(null);
                        if (name?.trim() && name.trim() !== pat.name) onRenamePattern(idx, name.trim());
                      }}
                    />
                  </div>
                );
              }
              return (
              <button
                key={pat.name + idx}
                onContextMenu={(e) => {
                  e.preventDefault();
                  onSelectPattern(idx);
                  setPatternMenu({ idx, x: e.clientX, y: e.clientY });
                }}
                onKeyDown={(e) => {
                  if (e.key !== "F2" && e.key !== "Delete") return;
                  // Handled here, so Delete doesn't also remove the clips selected on the grid.
                  e.preventDefault();
                  e.stopPropagation();
                  if (e.key === "F2") setRenaming(idx);
                  else requestDelete(idx);
                }}
                className={`picker-item ${audioPath ? "audio" : ""} ${idx === project.active_pattern ? "active" : ""}`}
                onPointerDown={(e) => beginDrag(e, { kind: "pattern", index: idx, name: pat.name })}
                onClick={() => onSelectPattern(idx)}
                title="Click to edit · drag onto the playlist to place it · right-click to rename or delete"
              >
                <span className="picker-bar" />
                <span className="picker-main">
                  <span className="picker-kind">
                    {audioPath ? <AudioLines size={11} /> : <LayoutGrid size={11} />}
                    <span className="picker-name">{pat.name}</span>
                  </span>
                  {audioPath ? <AudioThumb path={audioPath} fallback={shadow} /> : shadow}
                </span>
              </button>
              );
            })}
          </div>
        </div>
        <Splitter id="playlist.patterns" pane="before" size={112} min={84} max={320} label="Pattern list width" />

        {patternMenu && (
          <PatternMenu
            x={patternMenu.x}
            y={patternMenu.y}
            canDelete={project.patterns.length > 1}
            onRename={() => {
              setRenaming(patternMenu.idx);
              setPatternMenu(null);
            }}
            onDelete={() => {
              requestDelete(patternMenu.idx);
              setPatternMenu(null);
            }}
            onClose={closePatternMenu}
          />
        )}
        {deleting !== null && project.patterns[deleting] && (
          <ConfirmDelete
            name={project.patterns[deleting].name}
            clips={clips.filter((c) => c.patternIndex === deleting).length}
            onDelete={() => deletePattern(deleting)}
            onCancel={cancelDelete}
          />
        )}

        {/* Timeline: the whole song in small, then the grid. That scrolls both ways; ruler sticks to the top, track headers to the left */}
        <div className="pl-main">
        <SongOverview
          clips={clips}
          mutedTracks={mutedTracks}
          patterns={project.patterns}
          channels={project.channels}
          activePattern={project.active_pattern}
          totalBars={totalBars}
          barPx={barPx}
          minBarPx={ZOOM_MIN}
          maxBarPx={ZOOM_MAX}
          scrollRef={scrollRef}
          headerWidth={HEADER_W}
          telemetryRef={telemetryRef}
          loop={loop}
          onMark={(phase, bar, exact) => mark(phase, Math.min(bar, totalBars - 1 / 16), exact)}
          onGo={goToBar}
          onHold={(held) => {
            heldRef.current = held;
            if (!held) dropRoom();
          }}
          onZoom={zoomTo}
        />
        <div
          className={`pl-scroll tool-${tool}`}
          ref={(el) => {
            scrollRef.current = el;
            dropRef.current = el;
          }}
          onPointerMove={onGridPointerMove}
          onPointerLeave={() => setHover(null)}
          onContextMenu={(e) => e.preventDefault()}
          style={{ "--bar": `${barPx}px` } as React.CSSProperties}
        >
          <div className="pl-content" style={{ width: HEADER_W + gridW }}>
            <div
              className={`pl-ruler ${marking ? "marking" : ""}`}
              title="Click or drag to move the playhead, with Shift from bar to bar · drag with the right button to repeat a part, its edges to resize it, right-click to clear it"
              onPointerDown={(e) => {
                if ((e.button !== 0 && e.button !== 2) || rulerBar(e) < 0 || scrubRef.current || markRef.current) return;
                e.currentTarget.setPointerCapture(e.pointerId);
                const edge = pressedEdge(e);
                if (edge || e.button === 2) return mark(edge ?? "start", rulerBar(e), e.altKey);
                scrubRef.current = { bar: -1, frame: 0 };
                scrub(e);
              }}
              onPointerMove={(e) => {
                scrub(e);
                if (markRef.current) mark("move", Math.min(totalBars - 1 / 16, Math.max(0, rulerBar(e))), e.altKey);
              }}
              onPointerUp={(e) => {
                scrubRef.current = null;
                mark("end", 0, e.altKey);
              }}
              onPointerCancel={() => {
                scrubRef.current = null;
                markRef.current = null;
                setMarking(null);
              }}
            >
              <div className="pl-corner" />
              {loop && (
                <div className="song-loop" style={{ left: HEADER_W + loop.from * barPx, width: (loop.to - loop.from) * barPx }}>
                  <LoopEdges />
                </div>
              )}
              {grid.bars(totalBars).map(({ at, width, index, major }) => (
                <div key={at} className={`ruler-bar-num ${major ? "major" : ""}`} style={{ width: width * barPx }}>
                  {width * barPx >= 24 || major ? index + 1 : ""}
                </div>
              ))}
            </div>

            {timeChanges.length > 0 && (
              <TempoLane bpm={project.bpm} changes={timeChanges} grid={grid} barPx={barPx} onChange={onTimeChangesChange} onAdd={onAddTimeChange} />
            )}

            {markers.length > 0 && (
              <SongMarkers
                markers={markers}
                grid={grid}
                barPx={barPx}
                songBars={songEnd}
                renaming={renamingMarker}
                onRenaming={setRenamingMarker}
                onChange={onMarkersChange}
                onAdd={addMarker}
                onSeek={(bar) => {
                  onSeek(bar * 16);
                  onSetHint(`Song position: bar ${fmtBar(bar)}`);
                }}
              />
            )}

            <div className="playlist-rows">
              {Array.from({ length: totalTracks }, (_, trIdx) => {
                const muted = mutedTracks.has(trIdx);
                const rowClips = clips.filter((c) => c.track === trIdx);
                return (
                  <div key={trIdx} className={`pl-row ${muted ? "muted" : ""}`} style={{ height: ROW_H }}>
                    <div className="pl-track-header">
                      <span className="pl-track-name">Track {trIdx + 1}</span>
                      <button
                        className={`pl-arm ${recorder.armed === trIdx || (recorder.busy && recorder.track === trIdx) ? "armed" : ""} ${
                          recorder.phase === "recording" && recorder.track === trIdx ? "running" : ""
                        }`}
                        onClick={() => recorder.arm(recorder.armed === trIdx ? null : trIdx)}
                        disabled={recorder.busy}
                        title={recorder.armed === trIdx ? "Don't record onto this track" : "Record onto this track"}
                        aria-label={`Record onto track ${trIdx + 1}`}
                        aria-pressed={recorder.armed === trIdx}
                      >
                        <Circle size={9} fill="currentColor" />
                      </button>
                      <button
                        className={`mute-led ${!muted ? "on" : "off"}`}
                        onClick={() => toggleTrackMute(trIdx)}
                        title={muted ? "Unmute track" : "Mute track"}
                      />
                    </div>

                    <div
                      className="pl-lane"
                      data-track={trIdx}
                      style={{ width: gridW, ...lanes }}
                      onPointerDown={(e) => onLanePointerDown(e, trIdx)}
                      onPointerMove={(e) => onLanePointerMove(e, trIdx)}
                    >
                      {dropAt && dropAt.track === trIdx && (
                        <div
                          className="pl-ghost pl-drop-ghost"
                          style={{
                            left: dropAt.bar * barPx,
                            width: Math.min(dropAt.widthBars, totalBars - dropAt.bar) * barPx,
                          }}
                        >
                          {dropAt.label}
                        </div>
                      )}
                      {showGhost && hover.track === trIdx && (
                        <div
                          className="pl-ghost"
                          style={{
                            left: ghostBar * barPx,
                            width: Math.min(lenFor(project.active_pattern, ghostBar), totalBars - ghostBar) * barPx,
                          }}
                        />
                      )}

                      {rowClips.map((clip) => {
                        const pat = project.patterns[clip.patternIndex];
                        const clipSound = pat ? audioClipSound(pat, project.channels, project.bpm) : null;
                        const shadow = pat && (
                          <PatternShadow
                            pattern={pat}
                            channels={project.channels}
                            lengthSteps={clip.lengthBars * 16}
                            className="pl-clip-shadow"
                          />
                        );
                        return (
                          <div
                            key={clip.id}
                            className={`pl-clip ${clipSound ? "audio" : ""} ${clip.muted ? "clip-muted" : ""} ${
                              selected.has(clip.id) ? "clip-selected" : ""
                            }`}
                            style={{ left: clip.bar * barPx, width: clip.lengthBars * barPx }}
                            onPointerDown={(e) => onClipPointerDown(e, clip)}
                            onPointerEnter={() => onClipPointerEnter(clip)}
                            title={`${pat?.name ?? "Pattern"} · bar ${fmtBar(clip.bar)} · right-click (hold and drag) to delete · Alt+drag to place freely`}
                          >
                            <div className="pl-clip-head">{pat?.name ?? "Pattern"}</div>
                            {pat && !clipSound && (
                              <PatternEnds
                                patternBars={pat.num_steps / 16}
                                clipBars={clip.lengthBars}
                                barPx={barPx}
                              />
                            )}
                            {pat && clipSound ? (
                              <ClipWaveform
                                sound={clipSound}
                                time={time}
                                bar={clip.bar}
                                loopBars={patternLoopSteps(pat) / 16}
                                offsetBars={clip.offsetBars}
                                barPx={barPx}
                                fallback={shadow}
                              />
                            ) : (
                              shadow
                            )}
                            {clipSound && (
                              <ClipFades
                                fadeIn={clip.fadeIn}
                                fadeOut={clip.fadeOut}
                                width={clip.lengthBars * barPx}
                                barPx={barPx}
                                onGrab={(e, side) => grabFade(e, clip, side)}
                                onReset={(side) => setClips((prev) => prev.map((c) => (c.id === clip.id ? setFade(c, side, 0) : c)))}
                              />
                            )}
                            {clipSound && <span className="pl-clip-trim" />}
                            <span className="pl-clip-resize" />
                          </div>
                        );
                      })}
                      {recording && recorder.track === trIdx && (
                        <LiveClip recorder={recorder} telemetryRef={telemetryRef} barPx={barPx} grid={grid} view={laneView} />
                      )}
                      {automation
                        .filter((c) => c.track === trIdx)
                        .map((c) => (
                          <AutomationClipBox
                            key={`a${c.id}`}
                            clip={c}
                            label={autoLabel(c)}
                            parts={autoParts(c)}
                            barPx={barPx}
                            totalBars={totalBars}
                            grid={grid}
                            selected={editingAuto === c.id}
                            onSelect={() => setEditingAuto(c.id)}
                            onChange={changeAuto}
                            onRemove={() => removeAuto(c.id)}
                          />
                        ))}
                    </div>
                  </div>
                );
              })}

              <div className="pl-playhead-overlay" style={{ left: HEADER_W, width: gridW }}>
                {loop && <div className="song-loop" style={{ left: loop.from * barPx, width: (loop.to - loop.from) * barPx }} />}
                <div className="pl-playhead-line" ref={playheadRef}>
                  <span className="playhead-trail" style={{ width: TRAIL_W }} />
                </div>
              </div>
            </div>
          </div>
        </div>
        </div>
      </div>

      <RecordBar
        recorder={recorder}
        telemetryRef={telemetryRef}
        time={time}
        onListen={(step) => {
          onSeek(step);
          if (!telemetryRef.current.is_playing || !telemetryRef.current.song_mode) onTogglePlaySong?.();
        }}
        heard={heardPass}
        onChoose={choosePass}
      />

      {editingClip && (
        <AutomationEditor
          clip={editingClip}
          label={autoLabel(editingClip)}
          parts={autoParts(editingClip)}
          project={project}
          plugins={plugins}
          onChange={changeAuto}
          onClose={() => setEditingAuto(null)}
        />
      )}
    </section>
  );
};
