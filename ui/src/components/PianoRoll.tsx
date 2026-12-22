import React, { useCallback, useEffect, useRef, useState } from "react";
import { getSetting, useSetting } from "../settings/settings";
import { PlayheadTrail } from "../playlist/playheadTrail";
import {
  Play,
  Pause,
  Pencil,
  Paintbrush,
  Eraser,
  Scissors,
  MousePointer2,
  Magnet,
  Music2,
  AlignStartVertical,
  Circle,
  Trash2,
  WandSparkles,
  ZoomIn,
  ZoomOut,
  Maximize2,
  Minimize2,
} from "lucide-react";
import { patternLoopSteps, type Channel, type Pattern, type PianoNote, type Signature, type Telemetry } from "../types";
import { usePopup } from "../actions/popups";
import { barSteps, beatGroup } from "../tempo/songTime";
import { NoteToolsPanel } from "../pianoroll/NoteToolsPanel";
import { runNoteTool, type NoteTool } from "../pianoroll/noteTools";
import { useCommands } from "../actions/commandStore";
import { isTypingTarget, usePaneFocus } from "../paneFocus";
import { accent, accentHi, accentRgb } from "../settings/accent";

interface PianoRollProps {
  channel: Channel | undefined;
  pattern: Pattern;
  /** What the pattern is played in. */
  signature: Signature;
  nextNoteId: number;
  telemetryRef: React.MutableRefObject<Telemetry>;
  isPlayingPattern?: boolean;
  onTogglePlayPattern?: () => void;
  /** Notes played on a keyboard go into the pattern, which loops over at least `minLoop` steps. */
  recordingNotes?: boolean;
  minLoop?: number;
  onToggleRecordNotes?: () => void;
  isExpanded?: boolean;
  onToggleExpand?: () => void;
  onUpdateNotes: (channelId: number, notes: PianoNote[]) => void;
  onPreviewNoteOn: (channelId: number, pitch: number, velocity: number) => void;
  onPreviewNoteOff: (channelId: number, pitch: number) => void;
  onSwitchToPlaylist?: () => void;
  onSetHint: (text: string) => void;
  /** Notes held on the computer keyboard: midi -> channel id. Lit on the keyboard. */
  heldNotesRef?: React.MutableRefObject<Map<number, number>>;
}

/** Fade-in and fade-out of a pressed key's glow, in ms. */
const PRESS_ATTACK = 40;
const PRESS_RELEASE = 260;

const MIN_PITCH = 24; // C1
const MAX_PITCH = 96; // C7
const KEY_WIDTH = 54;
/** The light behind the playhead at its longest, in pixels, and its streaks: how far down, how long. */
const TRAIL_W = 220;
const TRAIL_STREAKS = [[0.08, 0.8], [0.21, 0.5], [0.37, 1], [0.52, 0.62], [0.68, 0.9], [0.83, 0.45], [0.93, 0.75]];
const HSCROLL_H = 22;
const SCROLL_BTN = 20;
const VSCROLL_W = 20;
const RULER_TOP = HSCROLL_H;
const RULER_H = 22;
const GRID_TOP = HSCROLL_H + RULER_H;
const VEL_LANE_H = 54;
const ROW_H = 16;
const BASE_STEP_W = 24; // 384 px per bar at 1x zoom (FL-like default)
const ZOOM_MIN = 0.2;
const ZOOM_MAX = 4;
const FREE_MIN_DUR = 0.125;
const freeStep = (v: number) => Math.round(v * 64) / 64;

/** Shared across Piano Roll tabs so you can copy from one channel and paste into another. */
let pianoClipboard: { notes: PianoNote[]; originBar: number } | null = null;

const cloneNotes = (list: PianoNote[]): PianoNote[] => list.map((n) => ({ ...n }));
const pluralNotes = (n: number) => `${n} note${n === 1 ? "" : "s"}`;
const NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const isBlackKey = (midi: number) => [1, 3, 6, 8, 10].includes(midi % 12);
const midiLabel = (midi: number) => `${NOTE_NAMES[midi % 12]}${Math.floor(midi / 12) - 1}`;

/** Scales the roll can highlight: semitone offsets from the root. */
const SCALES: { id: string; label: string; steps: number[] }[] = [
  { id: "off", label: "No scale", steps: [] },
  { id: "major", label: "Major", steps: [0, 2, 4, 5, 7, 9, 11] },
  { id: "minor", label: "Minor (natural)", steps: [0, 2, 3, 5, 7, 8, 10] },
  { id: "harmonic-minor", label: "Harmonic minor", steps: [0, 2, 3, 5, 7, 8, 11] },
  { id: "melodic-minor", label: "Melodic minor", steps: [0, 2, 3, 5, 7, 9, 11] },
  { id: "dorian", label: "Dorian", steps: [0, 2, 3, 5, 7, 9, 10] },
  { id: "phrygian", label: "Phrygian", steps: [0, 1, 3, 5, 7, 8, 10] },
  { id: "lydian", label: "Lydian", steps: [0, 2, 4, 6, 7, 9, 11] },
  { id: "mixolydian", label: "Mixolydian", steps: [0, 2, 4, 5, 7, 9, 10] },
  { id: "locrian", label: "Locrian", steps: [0, 1, 3, 5, 6, 8, 10] },
  { id: "major-pentatonic", label: "Major pentatonic", steps: [0, 2, 4, 7, 9] },
  { id: "minor-pentatonic", label: "Minor pentatonic", steps: [0, 3, 5, 7, 10] },
  { id: "blues", label: "Blues", steps: [0, 3, 5, 6, 7, 10] },
  { id: "whole-tone", label: "Whole tone", steps: [0, 2, 4, 6, 8, 10] },
];

const SCALE_KEY = "ghostnote.roll.scale";

const loadScale = (): { root: number; id: string } => {
  try {
    const v = JSON.parse(localStorage.getItem(SCALE_KEY) ?? "null");
    if (v && Number.isInteger(v.root) && v.root >= 0 && v.root < 12 && SCALES.some((sc) => sc.id === v.id)) {
      return { root: v.root, id: v.id };
    }
  } catch {
    /* no saved scale */
  }
  return { root: 0, id: "off" };
};

const SNAP_OPTIONS: { label: string; steps: number }[] = [
  { label: "1/4", steps: 4 },
  { label: "1/8", steps: 2 },
  { label: "1/16", steps: 1 },
  { label: "1/32", steps: 0.5 },
];

type Tool = "draw" | "paint" | "delete" | "slice" | "select";

const TOOLS: { id: Tool; label: string; hint: string; icon: React.ReactNode }[] = [
  { id: "draw", label: "Draw", hint: "Click to add · drag to move · drag the end to resize", icon: <Pencil size={13} /> },
  { id: "paint", label: "Paint", hint: "Drag to paint notes at the last note length", icon: <Paintbrush size={13} /> },
  { id: "delete", label: "Delete", hint: "Click or drag over notes to delete", icon: <Eraser size={13} /> },
  { id: "slice", label: "Slice", hint: "Click inside a note to split it at the snap grid", icon: <Scissors size={13} /> },
  { id: "select", label: "Select", hint: "Drag a box or Shift-click · arrows transpose/nudge · Delete removes", icon: <MousePointer2 size={13} /> },
];

type DragMode =
  | { type: "create"; noteId: number; anchorStep: number; pitch: number }
  | {
      type: "move";
      anchorStep: number;
      anchorPitch: number;
      lastPitch: number;
      origin: Map<number, { start: number; pitch: number }>;
    }
  | { type: "resize"; noteId: number }
  | { type: "piano"; pitch: number }
  | { type: "velocity" }
  | { type: "paint"; lastPitch: number }
  | { type: "erase" }
  | { type: "marquee"; x0: number; y0: number; x1: number; y1: number; base: Set<number> }
  | { type: "pan"; startX: number; startY: number; scrollX0: number; scrollY0: number }
  | { type: "hscroll"; grabOffset: number; virtualSteps: number; edgePush: number }
  | {
      type: "hscroll-zoom";
      edge: "left" | "right";
      startX: number;
      startStep: number;
      endStep: number;
      virtualSteps: number;
    }
  | { type: "hscroll-btn"; dir: -1 | 1; downAt: number }
  | { type: "vscroll"; grabOffset: number }
  | { type: "vscroll-btn"; dir: -1 | 1; downAt: number }
  | { type: "zoom-box"; startY: number; zoom0: number; anchorStep: number; moved: boolean };

type ScrollHover =
  | "left"
  | "right"
  | "fit"
  | "thumb"
  | "thumb-left"
  | "thumb-right"
  | "track"
  | "vup"
  | "vdown"
  | "vthumb"
  | "vtrack"
  | null;

export const PianoRoll: React.FC<PianoRollProps> = ({
  channel,
  pattern,
  signature,
  nextNoteId,
  recordingNotes = false,
  minLoop = 0,
  onToggleRecordNotes,
  telemetryRef,
  isPlayingPattern,
  onTogglePlayPattern,
  isExpanded,
  onToggleExpand,
  onUpdateNotes,
  onPreviewNoteOn: playNoteOn,
  onPreviewNoteOff,
  onSwitchToPlaylist,
  onSetHint,
  heldNotesRef,
}) => {
  // Bars and beats, in steps.
  const metreRef = useRef({ bar: 16, group: 4 });
  metreRef.current = { bar: barSteps(signature), group: beatGroup(signature) };
  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [tool, setTool] = useState<Tool>("draw");
  const onPreviewNoteOn: PianoRollProps["onPreviewNoteOn"] = (...note) => {
    if (getSetting("roll.preview")) playNoteOn(...note);
  };
  const [snapSteps, setSnapSteps] = useState(() => Number(getSetting("roll.snap")));
  const [scale, setScale] = useState(loadScale);
  // Pitch classes (0 = the root) that belong to the highlighted scale; the renderer reads the ref.
  const scaleRef = useRef<{ root: number; pcs: Set<number> } | null>(null);
  scaleRef.current =
    scale.id === "off" ? null : { root: scale.root, pcs: new Set(SCALES.find((sc) => sc.id === scale.id)?.steps ?? []) };
  const changeScale = (next: { root: number; id: string }) => {
    setScale(next);
    try {
      localStorage.setItem(SCALE_KEY, JSON.stringify(next));
    } catch {
      /* not remembered */
    }
  };
  const pane = usePaneFocus("roll");
  const [selected, setSelected] = useState<Set<number>>(new Set());

  // View + interaction state lives in refs: the canvas redraws every frame and
  // the pointer handlers need the latest values without re-rendering React.
  const viewRef = useRef({ scrollX: 0, scrollY: (MAX_PITCH - 72) * ROW_H, zoomX: 1 });
  // Pressed keys: when each went down or up, for the glow.
  const pressRef = useRef(new Map<number, { down: boolean; t: number; from: number }>());
  const hoverPitchRef = useRef<number | null>(null);
  const scrollHoverRef = useRef<ScrollHover>(null);
  const selectedRef = useRef(selected);
  selectedRef.current = selected;
  const notesRef = useRef<PianoNote[]>([]);
  const localIdRef = useRef<number>(nextNoteId);
  /** What a note tool would make of the notes, while its panel is open. */
  const previewRef = useRef<PianoNote[] | null>(null);
  const lastLenRef = useRef<number>(1);
  const trailRef = useRef(new PlayheadTrail(TRAIL_W));
  const dragRef = useRef<DragMode | null>(null);
  const numStepsRef = useRef(pattern.num_steps);
  numStepsRef.current = pattern.num_steps;
  const loopStepsRef = useRef(patternLoopSteps(pattern));
  loopStepsRef.current = Math.max(minLoop, patternLoopSteps(pattern));

  const track = channel ? pattern.tracks.find((t) => t.channel_id === channel.id) : undefined;
  const notes = track?.notes ?? [];
  notesRef.current = notes;
  // Notes of the pattern's other channels, drawn as muted gray "ghosts" under the editable ones.
  // Display only: they never enter notesRef, so they can't be selected, hit-tested or edited.
  const ghostNotesRef = useRef<PianoNote[]>([]);
  const showGhosts = useSetting("roll.ghosts");
  ghostNotesRef.current = showGhosts ? pattern.tracks.filter((t) => t.channel_id !== channel?.id).flatMap((t) => t.notes) : [];
  if (nextNoteId > localIdRef.current) {
    localIdRef.current = nextNoteId;
  }

  // Selection is per channel.
  useEffect(() => {
    setSelected(new Set());
    // Bring the notes into view: this channel's own, else the pattern's other channels' (ghosts).
    const src = notesRef.current.length > 0 ? notesRef.current : ghostNotesRef.current;
    if (src.length === 0) return;
    let lo = Infinity;
    let hi = -Infinity;
    for (const n of src) {
      lo = Math.min(lo, n.pitch);
      hi = Math.max(hi, n.pitch);
    }
    const gridH = Math.max(80, (canvasRef.current?.clientHeight ?? 320) - GRID_TOP - VEL_LANE_H);
    const mid = (lo + hi) / 2;
    viewRef.current.scrollY = (MAX_PITCH - mid) * ROW_H + ROW_H / 2 - gridH / 2;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [channel?.id]);

  const totalGridH = (MAX_PITCH - MIN_PITCH + 1) * ROW_H;

  // --- Geometry -------------------------------------------------------------
  const getLayout = () => {
    const canvas = canvasRef.current;
    const w = canvas ? canvas.clientWidth : 800;
    const h = canvas ? canvas.clientHeight : 320;
    const gridW = Math.max(120, w - KEY_WIDTH - VSCROLL_W);
    const gridH = Math.max(80, h - GRID_TOP - VEL_LANE_H);
    const stepW = BASE_STEP_W * viewRef.current.zoomX;
    return { w, h, gridW, gridH, stepW };
  };

  const getHScrollMetrics = (cw: number, gridW: number, stepW: number, overrideVirtualSteps?: number) => {
    const leftBtnX = KEY_WIDTH;
    const fitBtnX = Math.max(leftBtnX + SCROLL_BTN * 2, cw - VSCROLL_W);
    const rightBtnX = fitBtnX - SCROLL_BTN;
    const trackX = leftBtnX + SCROLL_BTN;
    const trackW = Math.max(32, rightBtnX - trackX);
    const visibleSteps = gridW / stepW;
    const viewStartStep = viewRef.current.scrollX / stepW;
    const viewEndStep = viewStartStep + visibleSteps;
    // FL Studio model: document covers at least 4 bars or all notes + 1 bar,
    // and grows smoothly to match viewEndStep when scrolling right infinitely so
    // the thumb sits flush against > as you scroll past the end.
    const baseVirtual = Math.max(64, loopStepsRef.current + 16, viewEndStep);
    const virtualSteps = Math.max(overrideVirtualSteps ?? 0, baseVirtual);
    const thumbW = Math.max(32, Math.min(trackW, (visibleSteps / virtualSteps) * trackW));
    const maxScrollSteps = Math.max(1e-6, virtualSteps - visibleSteps);
    const ratio = Math.max(0, Math.min(1, viewStartStep / maxScrollSteps));
    const thumbX = trackX + ratio * (trackW - thumbW);
    return {
      leftBtnX,
      rightBtnX,
      fitBtnX,
      trackX,
      trackW,
      visibleSteps,
      virtualSteps,
      thumbW,
      thumbX,
      maxScrollSteps,
    };
  };

  const getVScrollMetrics = (cw: number, gridH: number) => {
    const vx = cw - VSCROLL_W;
    const upBtnY = RULER_TOP;
    const upBtnH = RULER_H;
    const velTop = GRID_TOP + gridH;
    const downBtnY = velTop - SCROLL_BTN;
    const trackY = upBtnY + upBtnH;
    const trackH = Math.max(24, downBtnY - trackY);
    const maxScrollY = Math.max(0, totalGridH - gridH);
    const thumbH = Math.max(26, Math.min(trackH, (gridH / Math.max(1, totalGridH)) * trackH));
    const ratio = maxScrollY > 0 ? Math.max(0, Math.min(1, viewRef.current.scrollY / maxScrollY)) : 0;
    const thumbY = trackY + ratio * (trackH - thumbH);
    return { vx, upBtnY, upBtnH, downBtnY, trackY, trackH, maxScrollY, thumbH, thumbY };
  };

  const hitTestScrollBar = (
    x: number,
    y: number,
    cw: number,
    gridW: number,
    gridH: number,
    stepW: number
  ): ScrollHover => {
    if (y >= 0 && y < HSCROLL_H && x >= KEY_WIDTH) {
      const m = getHScrollMetrics(cw, gridW, stepW);
      if (x >= m.leftBtnX && x < m.leftBtnX + SCROLL_BTN) return "left";
      if (x >= m.fitBtnX) return "fit";
      if (x >= m.rightBtnX && x < m.fitBtnX) return "right";
      if (x >= m.thumbX && x <= m.thumbX + m.thumbW) {
        const edgeW = Math.min(6, m.thumbW * 0.25);
        if (x <= m.thumbX + edgeW) return "thumb-left";
        if (x >= m.thumbX + m.thumbW - edgeW) return "thumb-right";
        return "thumb";
      }
      return "track";
    }
    const velTop = GRID_TOP + gridH;
    if (x >= cw - VSCROLL_W && y >= RULER_TOP && y < velTop) {
      const vm = getVScrollMetrics(cw, gridH);
      if (y < vm.trackY) return "vup";
      if (y >= vm.downBtnY) return "vdown";
      if (y >= vm.thumbY && y <= vm.thumbY + vm.thumbH) return "vthumb";
      return "vtrack";
    }
    return null;
  };

  const clampView = () => {
    const v = viewRef.current;
    const { gridH } = getLayout();
    // Left is clamped at bar 1 (step 0); right scrolls infinitely.
    v.scrollX = Math.max(0, v.scrollX);
    v.scrollY = Math.max(0, Math.min(Math.max(0, totalGridH - gridH), v.scrollY));
  };

  const xToStep = (x: number, stepW: number) => (x - KEY_WIDTH + viewRef.current.scrollX) / stepW;
  const stepToX = (s: number, stepW: number) => KEY_WIDTH + s * stepW - viewRef.current.scrollX;
  const yToPitch = (y: number) => {
    const row = Math.floor((y - GRID_TOP + viewRef.current.scrollY) / ROW_H);
    return Math.max(MIN_PITCH, Math.min(MAX_PITCH, MAX_PITCH - row));
  };
  const pitchToY = (pitch: number) => GRID_TOP + (MAX_PITCH - pitch) * ROW_H - viewRef.current.scrollY;

  const snapFloor = (val: number) => Math.floor(val / snapSteps) * snapSteps;
  const snapRound = (val: number) => Math.round(val / snapSteps) * snapSteps;

  // --- Renderer ---------------------------------------------------------------
  useEffect(() => {
    let raf = 0;
    let lastFrame = performance.now();

    const render = () => {
      const canvas = canvasRef.current;
      const container = containerRef.current;
      const ctx = canvas?.getContext("2d");
      const now = performance.now();
      const dt = Math.min(0.05, (now - lastFrame) / 1000);
      lastFrame = now;

      if (canvas && container && ctx) {
        const dpr = window.devicePixelRatio || 1;
        const cw = Math.max(100, container.clientWidth);
        const ch = Math.max(140, container.clientHeight);
        if (canvas.width !== Math.floor(cw * dpr) || canvas.height !== Math.floor(ch * dpr)) {
          canvas.width = Math.floor(cw * dpr);
          canvas.height = Math.floor(ch * dpr);
        }

        // Continuous scrolling while holding < / > / ^ / v or pushing the horizontal thumb against >.
        const activeDrag = dragRef.current;
        const gridWNow = Math.max(120, cw - KEY_WIDTH - VSCROLL_W);
        const stepWNow = BASE_STEP_W * viewRef.current.zoomX;
        if (activeDrag?.type === "hscroll-btn" && now - activeDrag.downAt > 150) {
          viewRef.current.scrollX = Math.max(0, viewRef.current.scrollX + activeDrag.dir * stepWNow * 28 * dt);
        } else if (activeDrag?.type === "hscroll" && activeDrag.edgePush > 0) {
          const speedStepsPerSec = 18 + Math.min(80, activeDrag.edgePush * 0.9);
          const advanceSteps = speedStepsPerSec * dt;
          viewRef.current.scrollX += advanceSteps * stepWNow;
          const visibleStepsNow = gridWNow / stepWNow;
          const viewEndNow = viewRef.current.scrollX / stepWNow + visibleStepsNow;
          if (viewEndNow > activeDrag.virtualSteps) activeDrag.virtualSteps = viewEndNow;
        } else if (activeDrag?.type === "vscroll-btn" && now - activeDrag.downAt > 150) {
          viewRef.current.scrollY += activeDrag.dir * 320 * dt;
        }

        clampView();

        ctx.save();
        ctx.scale(dpr, dpr);

        const loopSteps = loopStepsRef.current;
        const gridW = Math.max(120, cw - KEY_WIDTH - VSCROLL_W);
        const gridH = Math.max(80, ch - GRID_TOP - VEL_LANE_H);
        const stepW = BASE_STEP_W * viewRef.current.zoomX;
        const gridRight = KEY_WIDTH + gridW;
        const hoverPitch = hoverPitchRef.current;
        const sel = selectedRef.current;

        // Keys held right now: typed on the computer keyboard for this channel, or clicked.
        const held = new Set<number>();
        if (channel) {
          heldNotesRef?.current.forEach((chId, midi) => {
            if (chId === channel.id) held.add(midi);
          });
        }
        const pianoDrag = dragRef.current;
        if (pianoDrag?.type === "piano") held.add(pianoDrag.pitch);
        const presses = pressRef.current;
        const level = (p: { down: boolean; t: number; from: number }) =>
          p.down
            ? Math.min(1, p.from + (now - p.t) / PRESS_ATTACK)
            : Math.max(0, p.from * (1 - (now - p.t) / PRESS_RELEASE));
        for (const midi of held) {
          const p = presses.get(midi);
          if (p?.down) continue;
          presses.set(midi, { down: true, t: now, from: p ? level(p) : 0 });
          // A note played outside the visible range scrolls it into view.
          const y = pitchToY(midi);
          if (midi >= MIN_PITCH && midi <= MAX_PITCH && (y < GRID_TOP || y + ROW_H > GRID_TOP + gridH)) {
            viewRef.current.scrollY += y - (GRID_TOP + gridH / 2);
            clampView();
          }
        }
        const glow = new Map<number, number>();
        for (const [midi, p] of presses) {
          if (p.down && !held.has(midi)) {
            const released = { down: false, t: now, from: level(p) };
            presses.set(midi, released);
            glow.set(midi, released.from);
            continue;
          }
          const g = level(p);
          // Only a released key that has faded out goes; a key just pressed starts at 0.
          if (!p.down && g <= 0) presses.delete(midi);
          else glow.set(midi, Math.max(g, 0.05));
        }
        const [cr, cg, cb] = channel?.color ?? accentRgb();
        const noteFill = accent();
        const scaleNow = scaleRef.current;

        ctx.fillStyle = "#1c1c1c";
        ctx.fillRect(0, 0, cw, ch);

        const firstVisStep = Math.max(0, Math.floor(xToStep(KEY_WIDTH, stepW)));
        const lastVisStep = Math.ceil(xToStep(gridRight, stepW));

        // 1. Grid (clipped)
        ctx.save();
        ctx.beginPath();
        ctx.rect(KEY_WIDTH, GRID_TOP, gridW, gridH);
        ctx.clip();

        for (let pitch = MIN_PITCH; pitch <= MAX_PITCH; pitch++) {
          const y = pitchToY(pitch);
          if (y + ROW_H < GRID_TOP || y > GRID_TOP + gridH) continue;
          ctx.fillStyle = hoverPitch === pitch ? "#303030" : isBlackKey(pitch) ? "#1e1e1e" : "#242424";
          ctx.fillRect(KEY_WIDTH, y, gridW, ROW_H);
          if (scaleNow) {
            const rel = (pitch - scaleNow.root + 120) % 12;
            if (rel === 0) ctx.fillStyle = accent(0.24);
            else if (scaleNow.pcs.has(rel)) ctx.fillStyle = accent(0.10);
            else ctx.fillStyle = "rgba(0,0,0,0.22)";
            ctx.fillRect(KEY_WIDTH, y, gridW, ROW_H);
          }
          ctx.fillStyle = pitch % 12 === 0 ? "#3e3e3e" : "#191919";
          ctx.fillRect(KEY_WIDTH, y + ROW_H - 1, gridW, 1);
          const g = glow.get(pitch);
          if (g) {
            // Clearly light the entire row of any key pressed on the keyboard or piano keys.
            const grad = ctx.createLinearGradient(KEY_WIDTH, 0, KEY_WIDTH + Math.min(gridW, 440), 0);
            grad.addColorStop(0, `rgba(${cr},${cg},${cb},${0.46 * g})`);
            grad.addColorStop(1, `rgba(${cr},${cg},${cb},${0.26 * g})`);
            ctx.fillStyle = grad;
            ctx.fillRect(KEY_WIDTH, y, gridW, ROW_H);
            ctx.fillStyle = `rgba(255,255,255,${0.09 * g})`;
            ctx.fillRect(KEY_WIDTH, y, gridW, ROW_H);
            ctx.fillStyle = `rgba(${cr},${cg},${cb},${0.78 * g})`;
            ctx.fillRect(KEY_WIDTH, y, gridW, 1);
            ctx.fillRect(KEY_WIDTH, y + ROW_H - 1, gridW, 1);
          }
        }

        // Subtle shading beyond the current loop end (still editable infinitely to the right)
        const endX = stepToX(loopSteps, stepW);
        if (endX < gridRight) {
          const shadeStart = Math.max(KEY_WIDTH, endX);
          ctx.fillStyle = "rgba(0,0,0,0.16)";
          ctx.fillRect(shadeStart, GRID_TOP, gridRight - shadeStart, gridH);
        }

        // Infinite vertical grid lines across the visible horizontal range
        const subDivs = Math.max(1, Math.round(1 / snapSteps));
        const lineEvery = Math.max(1, snapSteps);
        const drawFine = stepW * lineEvery >= 6;
        const { bar, group } = metreRef.current;
        const drawBeats = stepW * group >= 6;
        const iStart = Math.max(0, Math.floor(firstVisStep * subDivs));
        const iEnd = Math.ceil(lastVisStep * subDivs);
        for (let i = iStart; i <= iEnd; i++) {
          const stepPos = i / subDivs;
          const isBar = Math.abs(stepPos % bar) < 1e-4;
          const isBeat = Math.abs((stepPos % bar) % group) < 1e-4;
          const isStep = Math.abs(stepPos % 1) < 1e-4;
          if (!isBar) {
            if (isBeat && !drawBeats) continue;
            if (!isBeat && (!drawFine || stepPos % lineEvery > 1e-4)) continue;
          }
          const x = stepToX(stepPos, stepW);
          if (x < KEY_WIDTH - 1 || x > gridRight) continue;
          ctx.fillStyle = isBar ? "#4e4e4e" : isBeat ? "#393939" : isStep ? "#2d2d2d" : "#262626";
          ctx.fillRect(Math.round(x), GRID_TOP, 1, gridH);
        }

        if (endX >= KEY_WIDTH && endX <= gridRight) {
          ctx.fillStyle = accent(0.38);
          ctx.fillRect(Math.round(endX), GRID_TOP, 1, gridH);
        }

        // Ghost notes: other channels' notes in this pattern, muted gray, under the editable notes.
        for (const n of ghostNotesRef.current) {
          const x = stepToX(n.start_step, stepW) + 1;
          const w = Math.max(6, n.duration_steps * stepW - 2);
          const y = pitchToY(n.pitch) + 1;
          const h = ROW_H - 2;
          if (y + h < GRID_TOP || y > GRID_TOP + gridH || x > gridRight || x + w < KEY_WIDTH) continue;
          ctx.globalAlpha = 0.3 + n.velocity * 0.15;
          ctx.fillStyle = "#8c8c8c";
          ctx.beginPath();
          ctx.roundRect(x, y, w, h, 3);
          ctx.fill();
          ctx.globalAlpha = 0.5;
          ctx.strokeStyle = "#6a6a6a";
          ctx.lineWidth = 1;
          ctx.stroke();
        }
        ctx.globalAlpha = 1;

        // Notes
        const curNotes = previewRef.current ?? notesRef.current;
        for (const n of curNotes) {
          const x = stepToX(n.start_step, stepW) + 1;
          const w = Math.max(6, n.duration_steps * stepW - 2);
          const y = pitchToY(n.pitch) + 1;
          const h = ROW_H - 2;
          if (y + h < GRID_TOP || y > GRID_TOP + gridH || x > gridRight || x + w < KEY_WIDTH) continue;
          const isSel = sel.has(n.id);

          ctx.globalAlpha = isSel ? 1 : 0.55 + n.velocity * 0.45;
          ctx.fillStyle = isSel ? accentHi() : noteFill;
          ctx.beginPath();
          ctx.roundRect(x, y, w, h, 3);
          ctx.fill();
          ctx.globalAlpha = 1;
          ctx.strokeStyle = isSel ? "#eeeeee" : "rgba(0,0,0,0.35)";
          ctx.lineWidth = 1;
          ctx.stroke();

          if (w >= 26) {
            ctx.fillStyle = "rgba(14,14,14,0.8)";
            ctx.font = "500 9.5px Inter, system-ui, sans-serif";
            ctx.fillText(midiLabel(n.pitch), x + 5, y + h - 3.5);
          }
        }

        // Marquee
        const drag = dragRef.current;
        if (drag?.type === "marquee") {
          const mx = Math.min(drag.x0, drag.x1);
          const my = Math.min(drag.y0, drag.y1);
          const mw = Math.abs(drag.x1 - drag.x0);
          const mh = Math.abs(drag.y1 - drag.y0);
          ctx.fillStyle = accent(0.12);
          ctx.fillRect(mx, my, mw, mh);
          ctx.strokeStyle = accentHi(0.7);
          ctx.strokeRect(mx + 0.5, my + 0.5, mw, mh);
        }

        // Playhead
        const t = telemetryRef.current;
        const phStep = t.playhead_step % loopSteps;
        const phX = stepToX(phStep, stepW);
        const trail = trailRef.current.next(phStep * stepW, t.is_playing);
        if (trail > 1) {
          const light = ctx.createLinearGradient(phX, 0, phX - trail, 0);
          light.addColorStop(0, accentHi(0.17));
          light.addColorStop(0.3, accentHi(0.06));
          light.addColorStop(1, accentHi(0));
          ctx.fillStyle = light;
          ctx.fillRect(phX - trail, GRID_TOP, trail, gridH);
          for (const [y, reach] of TRAIL_STREAKS) ctx.fillRect(phX - trail * reach, GRID_TOP + gridH * y, trail * reach, 1);
        }
        ctx.fillStyle = t.is_playing ? accentHi(0.9) : accentHi(0.3);
        ctx.fillRect(phX - 1, GRID_TOP, t.is_playing ? 3 : 2, gridH);
        ctx.restore();

        // 2. Keyboard (clipped)
        ctx.save();
        ctx.beginPath();
        ctx.rect(0, GRID_TOP, KEY_WIDTH, gridH);
        ctx.clip();
        for (let pitch = MIN_PITCH; pitch <= MAX_PITCH; pitch++) {
          const y = pitchToY(pitch);
          if (y + ROW_H < GRID_TOP || y > GRID_TOP + gridH) continue;
          const black = isBlackKey(pitch);
          const hov = hoverPitch === pitch;
          ctx.fillStyle = black ? (hov ? "#4a4a4a" : "#222222") : hov ? "#5f5f5f" : "#3d3d3d";
          ctx.fillRect(0, y, KEY_WIDTH - 1, ROW_H - 1);
          const g = glow.get(pitch);
          if (g) {
            // Pressed: the key fills with the channel's colour and shows the note's name.
            ctx.fillStyle = `rgba(${cr},${cg},${cb},${0.9 * g})`;
            ctx.fillRect(0, y, KEY_WIDTH - 1, ROW_H - 1);
            ctx.fillStyle = `rgba(255,255,255,${0.5 * g})`;
            ctx.fillRect(KEY_WIDTH - 3, y, 2, ROW_H - 1);
            ctx.fillStyle = `rgba(21,21,21,${g})`;
            ctx.font = "600 9.5px Inter, system-ui, sans-serif";
            ctx.fillText(midiLabel(pitch), 6, y + ROW_H - 4);
            continue;
          }
          if (scaleNow) {
            const rel = (pitch - scaleNow.root + 120) % 12;
            if (rel === 0 || scaleNow.pcs.has(rel)) {
              ctx.fillStyle = rel === 0 ? accentHi() : accent(0.7);
              ctx.fillRect(KEY_WIDTH - 7, y + 3, 4, ROW_H - 7);
            }
          }
          if (pitch % 12 === 0) {
            ctx.fillStyle = "#a8a8a8";
            ctx.font = "500 9.5px Inter, system-ui, sans-serif";
            ctx.fillText(midiLabel(pitch), 6, y + ROW_H - 4);
          }
        }
        ctx.restore();

        // 3. Top FL-style horizontal scrollbar (< [   thumb   ] > [▪])
        const sb = getHScrollMetrics(
          cw,
          gridW,
          stepW,
          drag?.type === "hscroll" ? drag.virtualSteps : undefined
        );
        const sbHover = scrollHoverRef.current;

        // Top-left header cap above the piano keys
        ctx.fillStyle = "#202020";
        ctx.fillRect(0, 0, KEY_WIDTH - 1, GRID_TOP - 1);
        ctx.fillStyle = "rgba(255,255,255,0.1)";
        ctx.fillRect(KEY_WIDTH - 1, 0, 1, GRID_TOP);

        // Recessed horizontal scrollbar track
        ctx.fillStyle = "#1c1c1c";
        ctx.fillRect(KEY_WIDTH, 0, cw - KEY_WIDTH, HSCROLL_H);
        ctx.fillStyle = "rgba(0,0,0,0.35)";
        ctx.fillRect(sb.trackX, 1, sb.trackW, HSCROLL_H - 2);

        // FL-style high-contrast bordered horizontal thumb (pan middle, zoom left/right edges)
        const thumbActive = drag?.type === "hscroll" || drag?.type === "hscroll-zoom";
        const thumbHovered = sbHover === "thumb" || sbHover === "thumb-left" || sbHover === "thumb-right";
        const tx = Math.round(sb.thumbX) + 1;
        const tw = Math.max(18, Math.round(sb.thumbW) - 2);
        ctx.fillStyle = thumbActive ? accent(0.55) : thumbHovered ? "#646464" : "#525252";
        ctx.fillRect(tx, 2, tw, HSCROLL_H - 4);
        ctx.strokeStyle = thumbActive
          ? accentHi()
          : thumbHovered
            ? "#919191"
            : "#767676";
        ctx.lineWidth = 1;
        ctx.strokeRect(tx + 0.5, 2.5, tw - 1, HSCROLL_H - 5);

        // Helper for crisp FL-style bordered square buttons (<, >, ▪, ^, v)
        const drawSbButton = (
          bx: number,
          by: number,
          bw: number,
          bh: number,
          active: boolean,
          hovered: boolean,
          kind: "left" | "right" | "fit" | "up" | "down"
        ) => {
          ctx.fillStyle = active ? "#606060" : hovered ? "#444444" : "#323232";
          ctx.fillRect(bx + 1, by + 1, bw - 2, bh - 2);
          ctx.strokeStyle = active ? accentHi() : hovered ? "#787878" : "#525252";
          ctx.lineWidth = 1;
          ctx.strokeRect(bx + 0.5, by + 0.5, bw - 1, bh - 1);
          ctx.strokeStyle = active || hovered ? "#f3f3f3" : "#cbcbcb";
          ctx.fillStyle = active || hovered ? "#f3f3f3" : "#cbcbcb";
          const cx = bx + bw / 2;
          const cy = by + bh / 2;
          ctx.lineWidth = 1.5;
          if (kind === "left") {
            ctx.beginPath();
            ctx.moveTo(cx + 2.5, cy - 4);
            ctx.lineTo(cx - 2, cy);
            ctx.lineTo(cx + 2.5, cy + 4);
            ctx.stroke();
          } else if (kind === "right") {
            ctx.beginPath();
            ctx.moveTo(cx - 2.5, cy - 4);
            ctx.lineTo(cx + 2, cy);
            ctx.lineTo(cx - 2.5, cy + 4);
            ctx.stroke();
          } else if (kind === "up") {
            ctx.beginPath();
            ctx.moveTo(cx - 4, cy + 2);
            ctx.lineTo(cx, cy - 2.5);
            ctx.lineTo(cx + 4, cy + 2);
            ctx.stroke();
          } else if (kind === "down") {
            ctx.beginPath();
            ctx.moveTo(cx - 4, cy - 2);
            ctx.lineTo(cx, cy + 2.5);
            ctx.lineTo(cx + 4, cy - 2);
            ctx.stroke();
          } else {
            ctx.fillRect(Math.round(cx - 2), Math.round(cy - 2), 4, 4);
          }
        };

        drawSbButton(
          sb.leftBtnX,
          0,
          SCROLL_BTN,
          HSCROLL_H,
          drag?.type === "hscroll-btn" && drag.dir === -1,
          sbHover === "left",
          "left"
        );
        drawSbButton(
          sb.rightBtnX,
          0,
          SCROLL_BTN,
          HSCROLL_H,
          drag?.type === "hscroll-btn" && drag.dir === 1,
          sbHover === "right",
          "right"
        );
        drawSbButton(sb.fitBtnX, 0, VSCROLL_W, HSCROLL_H, drag?.type === "zoom-box", sbHover === "fit", "fit");

        // Bottom hairline under top scrollbar
        ctx.fillStyle = "rgba(255,255,255,0.1)";
        ctx.fillRect(KEY_WIDTH, HSCROLL_H - 1, cw - KEY_WIDTH, 1);

        // 4. Bar ruler (directly below the scrollbar)
        ctx.fillStyle = "#1c1c1c";
        ctx.fillRect(KEY_WIDTH, RULER_TOP, gridW, RULER_H);
        ctx.fillStyle = "rgba(255,255,255,0.08)";
        ctx.fillRect(0, GRID_TOP - 1, gridRight, 1);
        ctx.save();
        ctx.beginPath();
        ctx.rect(KEY_WIDTH, RULER_TOP, gridW, RULER_H);
        ctx.clip();
        ctx.font = "500 10px Inter, system-ui, sans-serif";
        const labelEvery =
          [bar, bar * 2].find((n) => stepW * n >= 28) ?? bar * 4;
        const beats = stepW * group >= 34;
        const firstLabel = Math.max(0, Math.floor(firstVisStep / labelEvery) * labelEvery);
        for (let s = firstLabel; s <= lastVisStep + labelEvery; s += labelEvery) {
          for (let at = s; at < (beats ? s + bar : s + 1); at += group) {
            const x = stepToX(at, stepW);
            if (x < KEY_WIDTH - 32 || x > gridRight) continue;
            const number = Math.floor(s / bar) + 1;
            ctx.fillStyle = at === s ? "#c5c5c5" : "#717171";
            ctx.fillText(at === s ? `${number}` : `${number}.${(at - s) / group + 1}`, x + 4, RULER_TOP + 15);
          }
        }
        ctx.fillStyle = noteFill;
        ctx.beginPath();
        ctx.roundRect(phX - 3, GRID_TOP - 7, 7, 6, 2);
        ctx.fill();
        ctx.restore();

        // 5. Right FL-style vertical scrollbar (^ [ thumb ] v) directly under [▪]
        const vm = getVScrollMetrics(cw, gridH);
        const velTop = GRID_TOP + gridH;
        ctx.fillStyle = "#1c1c1c";
        ctx.fillRect(vm.vx, RULER_TOP, VSCROLL_W, velTop - RULER_TOP);
        ctx.fillStyle = "rgba(0,0,0,0.35)";
        ctx.fillRect(vm.vx + 1, vm.trackY, VSCROLL_W - 2, vm.trackH);
        ctx.fillStyle = "rgba(255,255,255,0.08)";
        ctx.fillRect(vm.vx, RULER_TOP, 1, velTop - RULER_TOP);

        const vThumbActive = drag?.type === "vscroll";
        const vThumbHover = sbHover === "vthumb";
        const vty = Math.round(vm.thumbY) + 1;
        const vth = Math.max(18, Math.round(vm.thumbH) - 2);
        ctx.fillStyle = vThumbActive ? accent(0.55) : vThumbHover ? "#646464" : "#525252";
        ctx.fillRect(vm.vx + 2, vty, VSCROLL_W - 4, vth);
        ctx.strokeStyle = vThumbActive ? accentHi() : vThumbHover ? "#919191" : "#767676";
        ctx.lineWidth = 1;
        ctx.strokeRect(vm.vx + 2.5, vty + 0.5, VSCROLL_W - 5, vth - 1);

        drawSbButton(
          vm.vx,
          vm.upBtnY,
          VSCROLL_W,
          vm.upBtnH,
          drag?.type === "vscroll-btn" && drag.dir === -1,
          sbHover === "vup",
          "up"
        );
        drawSbButton(
          vm.vx,
          vm.downBtnY,
          VSCROLL_W,
          SCROLL_BTN,
          drag?.type === "vscroll-btn" && drag.dir === 1,
          sbHover === "vdown",
          "down"
        );

        // 6. Velocity lane
        ctx.fillStyle = "#181818";
        ctx.fillRect(0, velTop, cw, VEL_LANE_H);
        ctx.fillStyle = "rgba(255,255,255,0.08)";
        ctx.fillRect(0, velTop, cw, 1);
        ctx.fillStyle = "#6c6c6c";
        ctx.font = "500 9.5px Inter, system-ui, sans-serif";
        ctx.fillText("VEL", 16, velTop + 30);
        ctx.save();
        ctx.beginPath();
        ctx.rect(KEY_WIDTH, velTop, gridW, VEL_LANE_H);
        ctx.clip();
        for (const n of curNotes) {
          const x = stepToX(n.start_step, stepW) + 4;
          if (x < KEY_WIDTH - 8 || x > gridRight + 8) continue;
          const barH = Math.max(4, n.velocity * (VEL_LANE_H - 12));
          const y = velTop + VEL_LANE_H - 4 - barH;
          const isSel = sel.has(n.id);
          ctx.fillStyle = isSel ? accentHi(0.7) : accent(0.5);
          ctx.fillRect(x + 1.5, y, 2, barH);
          ctx.fillStyle = isSel ? accentHi() : noteFill;
          ctx.beginPath();
          ctx.arc(x + 2.5, y, 3, 0, Math.PI * 2);
          ctx.fill();
        }
        ctx.restore();

        ctx.restore();
      }
      raf = requestAnimationFrame(render);
    };

    raf = requestAnimationFrame(render);
    return () => cancelAnimationFrame(raf);
    // Geometry helpers read refs; these are the inputs that change drawing rules.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [channel, pattern.num_steps, snapSteps, telemetryRef]);

  // --- Wheel: scroll, Shift or top scrollbar = horizontal, Ctrl = zoom (non-passive so we can stop page zoom)
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const v = viewRef.current;
      const rect = canvas.getBoundingClientRect();
      const localY = e.clientY - rect.top;
      if (e.ctrlKey) {
        const { stepW } = getLayout();
        const anchor = (e.clientX - rect.left - KEY_WIDTH + v.scrollX) / stepW;
        v.zoomX = Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, v.zoomX * (e.deltaY < 0 ? 1.15 : 1 / 1.15)));
        const next = getLayout().stepW;
        v.scrollX = anchor * next - (e.clientX - rect.left - KEY_WIDTH);
      } else if (e.shiftKey || localY < GRID_TOP) {
        v.scrollX += e.deltaY + e.deltaX;
      } else {
        v.scrollY += e.deltaY * 0.55;
        v.scrollX += e.deltaX;
      }
      clampView();
    };
    canvas.addEventListener("wheel", onWheel, { passive: false });
    return () => canvas.removeEventListener("wheel", onWheel);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // --- Note edit helpers (undo is the project's: see ui/src/history) -------
  const commit = (next: PianoNote[]) => {
    if (!channel) return;
    notesRef.current = next;
    onUpdateNotes(channel.id, next);
  };

  const deleteNotes = (ids: Set<number>) => {
    if (ids.size === 0) return;
    commit(notesRef.current.filter((n) => !ids.has(n.id)));
    setSelected((prev) => {
      const next = new Set([...prev].filter((id) => !ids.has(id)));
      return next.size === prev.size ? prev : next;
    });
  };

  const copySelection = (cut = false) => {
    const sel = selectedRef.current;
    const src = sel.size > 0 ? notesRef.current.filter((n) => sel.has(n.id)) : notesRef.current;
    if (src.length === 0) return;
    const minStart = Math.min(...src.map((n) => n.start_step));
    const { bar } = metreRef.current;
    const originBar = Math.floor(minStart / bar) * bar;
    pianoClipboard = { notes: cloneNotes(src), originBar };
    if (cut) {
      deleteNotes(new Set(src.map((n) => n.id)));
      onSetHint(`Cut ${pluralNotes(src.length)}`);
    } else {
      onSetHint(`Copied ${pluralNotes(src.length)}`);
    }
  };

  /** FL-style stride for latching / collision-free pasting of a note group. */
  const blockStride = (src: PianoNote[]) => {
    const minStart = Math.min(...src.map((n) => n.start_step));
    const maxEnd = Math.max(...src.map((n) => n.start_step + n.duration_steps));
    const span = maxEnd - minStart;
    // Short selections (<= 1 beat) latch contiguously (hi-hat rolls & chords);
    // multi-beat / bar selections latch to full bar boundaries just like FL Studio.
    if (span <= 4) return Math.max(snapSteps, span);
    const { bar } = metreRef.current;
    const blockStart = Math.floor(minStart / bar) * bar;
    const blockEnd = Math.ceil(maxEnd / bar) * bar;
    return Math.max(bar, blockEnd - blockStart);
  };

  const scrollNotesIntoViewRight = (created: PianoNote[]) => {
    if (created.length === 0) return;
    const { gridW, stepW } = getLayout();
    const newMaxEnd = Math.max(...created.map((n) => n.start_step + n.duration_steps));
    const rightPx = newMaxEnd * stepW;
    if (rightPx > viewRef.current.scrollX + gridW) {
      viewRef.current.scrollX = Math.max(0, rightPx - gridW + stepW * 2);
      clampView();
    }
  };

  const pasteClipboard = () => {
    if (!channel || !pianoClipboard || pianoClipboard.notes.length === 0) {
      onSetHint("Clipboard is empty");
      return;
    }
    const clip = pianoClipboard;
    const { stepW } = getLayout();
    const firstVisStep = Math.max(0, viewRef.current.scrollX / stepW);
    const { bar } = metreRef.current;
    const pasteBar = Math.floor(firstVisStep / bar) * bar;
    let offset = pasteBar - clip.originBar;
    const stride = blockStride(clip.notes);
    const existing = notesRef.current;
    // Never paste directly on top of existing identical notes; advance right to the next open slot.
    const collides = (off: number) =>
      clip.notes.some((cn) => {
        const targetStart = Math.max(0, cn.start_step + off);
        return existing.some(
          (en) => en.pitch === cn.pitch && Math.abs(en.start_step - targetStart) < 1e-3
        );
      });
    let guard = 0;
    while (collides(offset) && guard++ < 512) {
      offset += stride;
    }
    const created: PianoNote[] = clip.notes.map((n) => ({
      ...n,
      id: localIdRef.current++,
      start_step: Math.max(0, n.start_step + offset),
    }));
    commit([...notesRef.current, ...created]);
    setSelected(new Set(created.map((n) => n.id)));
    scrollNotesIntoViewRight(created);
    const landedBar = Math.floor(Math.min(...created.map((n) => n.start_step)) / bar) + 1;
    onSetHint(`Pasted ${pluralNotes(created.length)} at bar ${landedBar}`);
  };

  /** FL-style Ctrl+B: duplicate selection (or all notes) immediately to the right and select the copies. */
  const duplicateNotes = () => {
    if (!channel) return;
    const sel = selectedRef.current;
    const src = sel.size > 0 ? notesRef.current.filter((n) => sel.has(n.id)) : notesRef.current;
    if (src.length === 0) return;
    const delta = blockStride(src);
    const created: PianoNote[] = src.map((n) => ({
      ...n,
      id: localIdRef.current++,
      start_step: n.start_step + delta,
    }));
    commit([...notesRef.current, ...created]);
    setSelected(new Set(created.map((n) => n.id)));
    scrollNotesIntoViewRight(created);
    onSetHint(`Duplicated ${pluralNotes(created.length)}`);
  };

  const clearNotes = () => {
    commit([]);
    setSelected(new Set());
  };

  const quantize = () => {
    if (notesRef.current.length === 0) return;
    const sel = selectedRef.current;
    const targets = sel.size > 0 ? sel : null;
    commit(
      notesRef.current.map((n) => {
        if (targets && !targets.has(n.id)) return n;
        const start = Math.max(0, snapRound(n.start_step));
        const dur = Math.max(snapSteps, snapRound(n.duration_steps));
        return { ...n, start_step: start, duration_steps: dur };
      })
    );
    onSetHint(
      `Quantized ${pluralNotes(targets ? targets.size : notesRef.current.length)} to ${SNAP_OPTIONS.find((o) => o.steps === snapSteps)?.label}`
    );
  };

  // Chords, arpeggio, strum and humanize. What they would do is drawn in place of the notes until applied.
  const [chordsOpen, setChordsOpen] = usePopup("roll-chords");
  const [arpOpen, setArpOpen] = usePopup("roll-arp");
  const [strumOpen, setStrumOpen] = usePopup("roll-strum");
  const [humanizeOpen, setHumanizeOpen] = usePopup("roll-humanize");
  const [noteTool, setNoteTool] = useState<NoteTool["kind"] | null>(null);
  const [toolPreview, setToolPreview] = useState<NoteTool | null>(null);
  const toolsBtnRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const wanted = chordsOpen ? "chords" : arpOpen ? "arp" : strumOpen ? "strum" : humanizeOpen ? "humanize" : null;
    if (!wanted) return;
    [setChordsOpen, setArpOpen, setStrumOpen, setHumanizeOpen].forEach((set) => set(false));
    setNoteTool(wanted);
  }, [chordsOpen, arpOpen, strumOpen, humanizeOpen, setChordsOpen, setArpOpen, setStrumOpen, setHumanizeOpen]);
  const closeTools = useCallback(() => {
    setNoteTool(null);
    setToolPreview(null);
  }, []);
  useEffect(closeTools, [channel?.id, closeTools]);

  /** All notes of the channel after the tool ran on the selected ones, or on all if none are. */
  const withTool = (tool: NoteTool): { all: PianoNote[]; made: PianoNote[] } => {
    const targets = selected.size > 0 ? notes.filter((n) => selected.has(n.id)) : notes;
    const rest = selected.size > 0 ? notes.filter((n) => !selected.has(n.id)) : [];
    const scaleSteps = SCALES.find((sc) => sc.id === scale.id)?.steps ?? [];
    const made = runNoteTool(tool, targets, {
      minPitch: MIN_PITCH,
      maxPitch: MAX_PITCH,
      endStep: loopStepsRef.current,
      scale: scaleSteps.length > 0 ? { root: scale.root, steps: scaleSteps } : null,
    }).filter((n) => n.id !== 0 || !rest.some((r) => r.pitch === n.pitch && Math.abs(r.start_step - n.start_step) < 1e-3));
    return { all: [...rest, ...made], made };
  };
  previewRef.current = noteTool && toolPreview ? withTool(toolPreview).all : null;

  const applyTool = (tool: NoteTool) => {
    const { all, made } = withTool(tool);
    const ids = new Map(made.map((n) => [n, n.id || localIdRef.current++]));
    commit(all.map((n) => (ids.has(n) ? { ...n, id: ids.get(n)! } : n)));
    if (selected.size > 0) setSelected(new Set(ids.values()));
    onSetHint(`${{ chords: "Chords", arp: "Arpeggio", strum: "Strum", humanize: "Humanize" }[tool.kind]}: ${pluralNotes(made.length)}`);
    closeTools();
  };

  const zoomBy = (factor: number) => {
    const v = viewRef.current;
    const { gridW, stepW } = getLayout();
    const center = (v.scrollX + gridW / 2) / stepW;
    v.zoomX = Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, v.zoomX * factor));
    v.scrollX = center * getLayout().stepW - gridW / 2;
    clampView();
  };

  useCommands(
    "piano-roll",
    channel && notes.length > 0
      ? [
          { id: "roll.quantize", title: "Quantize notes", group: "Piano roll", keywords: "snap grid timing выровнять ноты по сетке квантизация", run: quantize },
          { id: "roll.clear", title: "Clear all notes of the channel", group: "Piano roll", keywords: "delete empty удалить очистить ноты", run: clearNotes },
        ]
      : [],
  );

  // FL-style Piano Roll shortcuts (while focused):
  // Ctrl+B duplicate, Ctrl+C/X/V copy/cut/paste, Ctrl+Z/Y/Shift+Z undo/redo,
  // Ctrl+A select all, Ctrl+D / Esc deselect, Ctrl+Q quantize,
  // Ctrl+Up/Down octave transpose (selected or all), Arrows transpose/nudge, Delete removes.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (isTypingTarget(e) || !pane.focusedRef.current) return;
      if (!channel) return;
      const ctrl = e.ctrlKey || e.metaKey;
      const sel = selectedRef.current;

      if (ctrl) {
        if (e.code === "KeyA") {
          e.preventDefault();
          const ids = notesRef.current.map((n) => n.id);
          setSelected(new Set(ids));
          if (ids.length > 0) onSetHint(`${pluralNotes(ids.length)} selected`);
          return;
        }
        if (e.code === "KeyD") {
          e.preventDefault();
          if (sel.size > 0) {
            setSelected(new Set());
            onSetHint("Selection cleared");
          }
          return;
        }
        if (e.code === "KeyB") {
          e.preventDefault();
          duplicateNotes();
          return;
        }
        if (e.code === "KeyC") {
          e.preventDefault();
          copySelection(false);
          return;
        }
        if (e.code === "KeyX") {
          e.preventDefault();
          copySelection(true);
          return;
        }
        if (e.code === "KeyV") {
          e.preventDefault();
          pasteClipboard();
          return;
        }
        if (e.code === "KeyQ") {
          e.preventDefault();
          quantize();
          return;
        }
        if (e.key === "ArrowUp" || e.key === "ArrowDown") {
          e.preventDefault();
          if (notesRef.current.length === 0) return;
          const delta = e.key === "ArrowUp" ? 12 : -12;
          const targets = sel.size > 0 ? sel : null;
          commit(
            notesRef.current.map((n) =>
              !targets || targets.has(n.id)
                ? { ...n, pitch: Math.max(MIN_PITCH, Math.min(MAX_PITCH, n.pitch + delta)) }
                : n
            )
          );
          onSetHint(`Transposed ${delta > 0 ? "+1" : "-1"} octave`);
          return;
        }
        return;
      }

      if (e.key === "Escape") {
        setSelected(new Set());
        return;
      }
      if (sel.size === 0) return;
      if (e.key === "Delete" || e.key === "Backspace") {
        e.preventDefault();
        deleteNotes(sel);
        return;
      }
      const dPitch = e.key === "ArrowUp" ? 1 : e.key === "ArrowDown" ? -1 : 0;
      const dStep = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
      if (dPitch === 0 && dStep === 0) return;
      e.preventDefault();
      const pitchMove = dPitch * (e.shiftKey ? 12 : 1);
      const stepMove = dStep * (e.shiftKey ? 0.25 : snapSteps);
      commit(
        notesRef.current.map((n) =>
          sel.has(n.id)
            ? {
                ...n,
                pitch: Math.max(MIN_PITCH, Math.min(MAX_PITCH, n.pitch + pitchMove)),
                start_step: Math.max(0, n.start_step + stepMove),
              }
            : n
        )
      );
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [channel, snapSteps, pattern.num_steps]);

  // --- Pointer ----------------------------------------------------------------
  const getLocalPos = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    return { x: e.clientX - rect.left, y: e.clientY - rect.top };
  };

  const hitTestNote = (x: number, y: number, stepW: number) => {
    for (let i = notesRef.current.length - 1; i >= 0; i--) {
      const n = notesRef.current[i];
      const nx = stepToX(n.start_step, stepW);
      const nw = Math.max(8, n.duration_steps * stepW);
      const ny = pitchToY(n.pitch);
      if (x >= nx && x <= nx + nw && y >= ny && y <= ny + ROW_H) {
        return { note: n, isResizeEdge: x >= nx + nw - Math.min(8, nw * 0.35) };
      }
    }
    return null;
  };

  const noteCovering = (pitch: number, step: number) =>
    notesRef.current.find(
      (n) => n.pitch === pitch && step >= n.start_step && step < n.start_step + n.duration_steps
    );

  const addNote = (pitch: number, start: number, len: number): PianoNote => {
    const note: PianoNote = {
      id: localIdRef.current++,
      pitch,
      start_step: Math.max(0, start),
      duration_steps: Math.max(FREE_MIN_DUR, len),
      velocity: 0.85,
    };
    commit([...notesRef.current, note]);
    return note;
  };

  const editVelocityAt = (x: number, y: number, velTop: number, stepW: number) => {
    const targetStep = xToStep(x, stepW);
    const newVel = Math.max(0.08, Math.min(1.0, 1 - (y - velTop - 6) / (VEL_LANE_H - 12)));
    let closestId: number | null = null;
    let bestDist = 0.75;
    for (const n of notesRef.current) {
      const dist = Math.abs(n.start_step - targetStep);
      if (dist < bestDist) {
        bestDist = dist;
        closestId = n.id;
      }
    }
    if (closestId === null) return;
    // Editing one selected note's velocity sets all selected notes to it.
    const sel = selectedRef.current;
    const group = sel.has(closestId) ? sel : new Set([closestId]);
    commit(notesRef.current.map((n) => (group.has(n.id) ? { ...n, velocity: newVel } : n)));
  };

  const updateCursor = (
    canvas: HTMLCanvasElement,
    x: number,
    y: number,
    cw: number,
    gridW: number,
    gridH: number,
    stepW: number,
    velTop: number
  ) => {
    const drag = dragRef.current;
    let cursor = "default";
    if (drag?.type === "pan" || drag?.type === "hscroll" || drag?.type === "vscroll") cursor = "grabbing";
    else if (drag?.type === "hscroll-zoom") cursor = "ew-resize";
    else if (drag?.type === "zoom-box") cursor = "ns-resize";
    else {
      const hitSb = hitTestScrollBar(x, y, cw, gridW, gridH, stepW);
      if (hitSb) {
        if (hitSb === "thumb-left" || hitSb === "thumb-right") cursor = "ew-resize";
        else if (hitSb === "thumb" || hitSb === "vthumb") cursor = "grab";
        else if (hitSb === "fit") cursor = "ns-resize";
        else cursor = "pointer";
      } else if (x < KEY_WIDTH || x >= cw - VSCROLL_W || y < GRID_TOP) cursor = "default";
      else if (y >= velTop) cursor = "ns-resize";
      else {
        const hit = hitTestNote(x, y, stepW);
        if (tool === "draw" || tool === "select") {
          cursor = hit ? (hit.isResizeEdge ? "ew-resize" : "grab") : tool === "draw" ? "crosshair" : "default";
        } else if (tool === "paint") cursor = "copy";
        else if (tool === "delete") cursor = "not-allowed";
        else if (tool === "slice") cursor = hit ? "col-resize" : "default";
      }
    }
    if (canvas.style.cursor !== cursor) canvas.style.cursor = cursor;
  };

  const startMove = (grab: PianoNote, x: number, stepW: number, ids: Set<number>) => {
    const origin = new Map<number, { start: number; pitch: number }>();
    for (const n of notesRef.current) {
      if (ids.has(n.id)) origin.set(n.id, { start: n.start_step, pitch: n.pitch });
    }
    dragRef.current = {
      type: "move",
      anchorStep: xToStep(x, stepW),
      anchorPitch: grab.pitch,
      lastPitch: grab.pitch,
      origin,
    };
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (!channel) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    const { x, y } = getLocalPos(e);
    const { w, gridW, gridH, stepW } = getLayout();
    const velTop = GRID_TOP + gridH;

    // Middle-mouse drag pans freely in X (infinite right) and Y.
    if (e.button === 1) {
      e.preventDefault();
      dragRef.current = {
        type: "pan",
        startX: x,
        startY: y,
        scrollX0: viewRef.current.scrollX,
        scrollY0: viewRef.current.scrollY,
      };
      return;
    }

    // Top FL-style horizontal scrollbar (< [  thumb  ] > [▪])
    if (y < HSCROLL_H && x >= KEY_WIDTH && e.button === 0) {
      const m = getHScrollMetrics(w, gridW, stepW);
      const hitSb = hitTestScrollBar(x, y, w, gridW, gridH, stepW);
      if (hitSb === "left" || hitSb === "right") {
        const dir: -1 | 1 = hitSb === "left" ? -1 : 1;
        viewRef.current.scrollX = Math.max(0, viewRef.current.scrollX + dir * stepW * 8);
        clampView();
        dragRef.current = { type: "hscroll-btn", dir, downAt: performance.now() };
        return;
      }
      if (hitSb === "fit") {
        const anchorStep = (viewRef.current.scrollX + gridW / 2) / stepW;
        dragRef.current = {
          type: "zoom-box",
          startY: y,
          zoom0: viewRef.current.zoomX,
          anchorStep,
          moved: false,
        };
        return;
      }
      if (hitSb === "thumb-left" || hitSb === "thumb-right") {
        const startStep = viewRef.current.scrollX / stepW;
        const endStep = startStep + gridW / stepW;
        dragRef.current = {
          type: "hscroll-zoom",
          edge: hitSb === "thumb-left" ? "left" : "right",
          startX: x,
          startStep,
          endStep,
          virtualSteps: m.virtualSteps,
        };
        return;
      }
      let grabOffset = x - m.thumbX;
      if (hitSb === "track") {
        const trackSpan = Math.max(1, m.trackW - m.thumbW);
        const ratio = Math.max(0, Math.min(1, (x - m.trackX - m.thumbW / 2) / trackSpan));
        viewRef.current.scrollX = Math.max(0, ratio * m.maxScrollSteps * stepW);
        clampView();
        grabOffset = m.thumbW / 2;
      }
      dragRef.current = {
        type: "hscroll",
        grabOffset,
        virtualSteps: m.virtualSteps,
        edgePush: 0,
      };
      return;
    }

    // Right FL-style vertical scrollbar (^ [ thumb ] v)
    if (x >= w - VSCROLL_W && y >= RULER_TOP && y < velTop && e.button === 0) {
      const vm = getVScrollMetrics(w, gridH);
      const hitSb = hitTestScrollBar(x, y, w, gridW, gridH, stepW);
      if (hitSb === "vup" || hitSb === "vdown") {
        const dir: -1 | 1 = hitSb === "vup" ? -1 : 1;
        viewRef.current.scrollY += dir * ROW_H * 3;
        clampView();
        dragRef.current = { type: "vscroll-btn", dir, downAt: performance.now() };
        return;
      }
      let grabOffset = y - vm.thumbY;
      if (hitSb === "vtrack") {
        const trackSpan = Math.max(1, vm.trackH - vm.thumbH);
        const ratio = Math.max(0, Math.min(1, (y - vm.trackY - vm.thumbH / 2) / trackSpan));
        viewRef.current.scrollY = ratio * vm.maxScrollY;
        clampView();
        grabOffset = vm.thumbH / 2;
      }
      dragRef.current = { type: "vscroll", grabOffset };
      return;
    }

    if (y >= velTop && x >= KEY_WIDTH && x < w - VSCROLL_W) {
      dragRef.current = { type: "velocity" };
      editVelocityAt(x, y, velTop, stepW);
      return;
    }
    if (x < KEY_WIDTH && y >= GRID_TOP && y < velTop) {
      const pitch = yToPitch(y);
      dragRef.current = { type: "piano", pitch };
      onPreviewNoteOn(channel.id, pitch, 0.85);
      onSetHint(`Audition ${channel.name} — ${midiLabel(pitch)}`);
      return;
    }
    if (y < GRID_TOP || y >= velTop || x < KEY_WIDTH || x >= w - VSCROLL_W) return;

    const hit = hitTestNote(x, y, stepW);
    const step = xToStep(x, stepW);

    // Right-click deletes with any tool.
    if (e.button === 2) {
      if (hit) deleteNotes(new Set([hit.note.id]));
      dragRef.current = { type: "erase" };
      return;
    }
    if (e.button !== 0) return;

    switch (tool) {
      case "delete":
        if (hit) deleteNotes(new Set([hit.note.id]));
        dragRef.current = { type: "erase" };
        return;

      case "slice": {
        if (!hit) return;
        const n = hit.note;
        const cut = e.altKey ? freeStep(step) : snapRound(step);
        if (cut > n.start_step && cut < n.start_step + n.duration_steps) {
          const right: PianoNote = {
            ...n,
            id: localIdRef.current++,
            start_step: cut,
            duration_steps: n.start_step + n.duration_steps - cut,
          };
          commit([
            ...notesRef.current.map((m) => (m.id === n.id ? { ...m, duration_steps: cut - n.start_step } : m)),
            right,
          ]);
        }
        return;
      }

      case "paint": {
        const pitch = yToPitch(y);
        const len = lastLenRef.current;
        const start = Math.max(0, Math.floor(step / len) * len);
        if (!noteCovering(pitch, start)) addNote(pitch, start, len);
        onPreviewNoteOn(channel.id, pitch, 0.85);
        dragRef.current = { type: "paint", lastPitch: pitch };
        return;
      }

      case "select": {
        if (hit) {
          if (e.shiftKey) {
            const next = new Set(selected);
            if (next.has(hit.note.id)) next.delete(hit.note.id);
            else next.add(hit.note.id);
            setSelected(next);
            return;
          }
          if (hit.isResizeEdge) {
            dragRef.current = { type: "resize", noteId: hit.note.id };
            return;
          }
          const ids = selected.has(hit.note.id) ? selected : new Set([hit.note.id]);
          setSelected(ids);
          onPreviewNoteOn(channel.id, hit.note.pitch, hit.note.velocity);
          startMove(hit.note, x, stepW, ids);
        } else {
          dragRef.current = {
            type: "marquee",
            x0: x,
            y0: y,
            x1: x,
            y1: y,
            base: e.shiftKey ? new Set(selected) : new Set(),
          };
          if (!e.shiftKey) setSelected(new Set());
        }
        return;
      }

      case "draw":
      default: {
        if (hit) {
          onPreviewNoteOn(channel.id, hit.note.pitch, hit.note.velocity);
          if (hit.isResizeEdge) {
            dragRef.current = { type: "resize", noteId: hit.note.id };
          } else if (e.shiftKey) {
            // FL-style Shift+drag clones the note (or selection) and drags the clones.
            const srcIds = selected.has(hit.note.id) ? selected : new Set([hit.note.id]);
            const clones = notesRef.current
              .filter((n) => srcIds.has(n.id))
              .map((n) => ({ ...n, id: localIdRef.current++ }));
            commit([...notesRef.current, ...clones]);
            const cloneIds = new Set(clones.map((c) => c.id));
            setSelected(cloneIds);
            const grabClone = clones.find((c) => c.pitch === hit.note.pitch && c.start_step === hit.note.start_step) ?? clones[0];
            startMove(grabClone, x, stepW, cloneIds);
          } else {
            const ids = selected.has(hit.note.id) ? selected : new Set([hit.note.id]);
            startMove(hit.note, x, stepW, ids);
          }
        } else {
          const pitch = yToPitch(y);
          const len = lastLenRef.current;
          const start = Math.max(0, e.altKey ? freeStep(step) : snapFloor(step));
          const note = addNote(pitch, start, len);
          setSelected(new Set());
          onPreviewNoteOn(channel.id, pitch, 0.85);
          dragRef.current = { type: "create", noteId: note.id, anchorStep: start, pitch };
        }
      }
    }
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (!channel) return;
    const { x, y } = getLocalPos(e);
    const { w, gridW, gridH, stepW } = getLayout();
    const velTop = GRID_TOP + gridH;

    hoverPitchRef.current = y >= GRID_TOP && y < velTop && x >= 0 && x < w - VSCROLL_W ? yToPitch(y) : null;
    scrollHoverRef.current = hitTestScrollBar(x, y, w, gridW, gridH, stepW);
    updateCursor(e.currentTarget, x, y, w, gridW, gridH, stepW, velTop);

    const drag = dragRef.current;
    if (!drag) return;

    if (drag.type === "hscroll-btn" || drag.type === "vscroll-btn") return;

    if (drag.type === "vscroll") {
      const vm = getVScrollMetrics(w, gridH);
      const trackSpan = Math.max(1, vm.trackH - vm.thumbH);
      const desiredY = y - drag.grabOffset;
      const ratio = Math.max(0, Math.min(1, (desiredY - vm.trackY) / trackSpan));
      viewRef.current.scrollY = ratio * vm.maxScrollY;
      clampView();
      return;
    }

    if (drag.type === "zoom-box") {
      const dy = y - drag.startY;
      if (Math.abs(dy) > 2) drag.moved = true;
      if (drag.moved) {
        const nextZoom = Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, drag.zoom0 * Math.pow(1.012, -dy)));
        viewRef.current.zoomX = nextZoom;
        const nextStepW = getLayout().stepW;
        viewRef.current.scrollX = Math.max(0, drag.anchorStep * nextStepW - gridW / 2);
        clampView();
      }
      return;
    }

    if (drag.type === "pan") {
      viewRef.current.scrollX = Math.max(0, drag.scrollX0 - (x - drag.startX));
      viewRef.current.scrollY = drag.scrollY0 - (y - drag.startY);
      clampView();
      return;
    }

    if (drag.type === "hscroll") {
      const m = getHScrollMetrics(w, gridW, stepW, drag.virtualSteps);
      const visibleSteps = m.visibleSteps;
      const thumbW = m.thumbW;
      const trackSpan = Math.max(1, m.trackW - thumbW);
      const desiredThumbX = x - drag.grabOffset;
      const overshoot = desiredThumbX + thumbW - (m.trackX + m.trackW);
      if (overshoot >= -1) {
        // Thumb hit the right end (>): smoothly glide further right infinitely in RAF!
        drag.edgePush = Math.max(8, overshoot + 10);
        const maxScrollSteps = Math.max(0, drag.virtualSteps - visibleSteps);
        viewRef.current.scrollX = Math.max(viewRef.current.scrollX, maxScrollSteps * stepW);
      } else {
        drag.edgePush = 0;
        const maxScrollSteps = Math.max(1e-6, drag.virtualSteps - visibleSteps);
        const ratio = Math.max(0, Math.min(1, (desiredThumbX - m.trackX) / trackSpan));
        viewRef.current.scrollX = Math.max(0, ratio * maxScrollSteps * stepW);
      }
      clampView();
      return;
    }

    if (drag.type === "hscroll-zoom") {
      const m = getHScrollMetrics(w, gridW, stepW, drag.virtualSteps);
      const dxSteps = ((x - drag.startX) / Math.max(1, m.trackW)) * drag.virtualSteps;
      const minVis = gridW / (BASE_STEP_W * ZOOM_MAX);
      const maxVis = gridW / (BASE_STEP_W * ZOOM_MIN);
      if (drag.edge === "right") {
        const nextVis = Math.max(minVis, Math.min(maxVis, drag.endStep + dxSteps - drag.startStep));
        viewRef.current.zoomX = Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, gridW / (BASE_STEP_W * nextVis)));
        const nextStepW = getLayout().stepW;
        viewRef.current.scrollX = Math.max(0, drag.startStep * nextStepW);
      } else {
        const nextStart = Math.max(0, Math.min(drag.endStep - minVis, drag.startStep + dxSteps));
        const nextVis = Math.max(minVis, Math.min(maxVis, drag.endStep - nextStart));
        viewRef.current.zoomX = Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, gridW / (BASE_STEP_W * nextVis)));
        const nextStepW = getLayout().stepW;
        viewRef.current.scrollX = Math.max(0, (drag.endStep - nextVis) * nextStepW);
      }
      clampView();
      return;
    }

    // Gently auto-scroll horizontally while dragging notes near the right/left edges.
    if (
      drag.type === "create" ||
      drag.type === "resize" ||
      drag.type === "move" ||
      drag.type === "paint" ||
      drag.type === "marquee"
    ) {
      const gridRight = KEY_WIDTH + gridW;
      if (x > gridRight - 24) {
        const delta = Math.min(28, (x - (gridRight - 24)) * 0.6);
        viewRef.current.scrollX += delta;
        if (drag.type === "marquee") drag.x0 -= delta;
      } else if (x < KEY_WIDTH + 24 && viewRef.current.scrollX > 0) {
        const prev = viewRef.current.scrollX;
        viewRef.current.scrollX = Math.max(0, prev - Math.min(28, (KEY_WIDTH + 24 - x) * 0.6));
        if (drag.type === "marquee") drag.x0 += prev - viewRef.current.scrollX;
      }
    }

    const step = xToStep(x, stepW);

    switch (drag.type) {
      case "velocity":
        editVelocityAt(x, y, velTop, stepW);
        return;

      case "piano": {
        const pitch = yToPitch(y);
        if (pitch !== drag.pitch) {
          onPreviewNoteOff(channel.id, drag.pitch);
          onPreviewNoteOn(channel.id, pitch, 0.85);
          drag.pitch = pitch;
        }
        return;
      }

      case "erase": {
        const hit = hitTestNote(x, y, stepW);
        if (hit) deleteNotes(new Set([hit.note.id]));
        return;
      }

      case "paint": {
        if (x < KEY_WIDTH || y < GRID_TOP || y >= velTop) return;
        const pitch = yToPitch(y);
        const len = lastLenRef.current;
        const start = Math.max(0, Math.floor(step / len) * len);
        if (!noteCovering(pitch, start)) addNote(pitch, start, len);
        if (pitch !== drag.lastPitch) {
          onPreviewNoteOff(channel.id, drag.lastPitch);
          onPreviewNoteOn(channel.id, pitch, 0.85);
          drag.lastPitch = pitch;
        }
        return;
      }

      case "marquee": {
        drag.x1 = x;
        drag.y1 = y;
        const s0 = xToStep(Math.min(drag.x0, drag.x1), stepW);
        const s1 = xToStep(Math.max(drag.x0, drag.x1), stepW);
        const pHi = yToPitch(Math.min(drag.y0, drag.y1));
        const pLo = yToPitch(Math.max(drag.y0, drag.y1));
        const next = new Set(drag.base);
        for (const n of notesRef.current) {
          const inside =
            n.pitch >= pLo && n.pitch <= pHi && n.start_step < s1 && n.start_step + n.duration_steps > s0;
          if (inside) next.add(n.id);
        }
        const prev = selectedRef.current;
        if (next.size !== prev.size || [...next].some((id) => !prev.has(id))) setSelected(next);
        return;
      }

      case "create": {
        const raw = step - drag.anchorStep;
        const dur = e.altKey ? Math.max(FREE_MIN_DUR, freeStep(raw)) : Math.max(snapSteps, snapRound(raw));
        commit(
          notesRef.current.map((n) => (n.id === drag.noteId ? { ...n, duration_steps: dur } : n))
        );
        return;
      }

      case "resize": {
        commit(
          notesRef.current.map((n) => {
            if (n.id !== drag.noteId) return n;
            const raw = step - n.start_step;
            const dur = e.altKey ? Math.max(FREE_MIN_DUR, freeStep(raw)) : Math.max(snapSteps, snapRound(raw));
            return { ...n, duration_steps: dur };
          })
        );
        return;
      }

      case "move": {
        const rawDelta = step - drag.anchorStep;
        const dStep = e.altKey ? freeStep(rawDelta) : snapRound(rawDelta);
        const dPitch = yToPitch(y) - drag.anchorPitch;
        const grabPitch = drag.anchorPitch + dPitch;
        if (grabPitch !== drag.lastPitch) {
          onPreviewNoteOff(channel.id, drag.lastPitch);
          onPreviewNoteOn(channel.id, grabPitch, 0.85);
          drag.lastPitch = grabPitch;
        }
        commit(
          notesRef.current.map((n) => {
            const o = drag.origin.get(n.id);
            if (!o) return n;
            return {
              ...n,
              pitch: Math.max(MIN_PITCH, Math.min(MAX_PITCH, o.pitch + dPitch)),
              start_step: Math.max(0, o.start + dStep),
            };
          })
        );
      }
    }
  };

  const handlePointerUp = () => {
    const drag = dragRef.current;
    if (drag && channel) {
      if (drag.type === "zoom-box" && !drag.moved) {
        // Click on the corner square resets zoom/scroll to bar 1 (or fits all notes).
        const v = viewRef.current;
        if (v.scrollX > 1 || Math.abs(v.zoomX - 1) > 0.05) {
          v.zoomX = 1;
          v.scrollX = 0;
        } else {
          const { gridW } = getLayout();
          const loopSteps = loopStepsRef.current;
          v.zoomX = Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, gridW / (BASE_STEP_W * Math.max(16, loopSteps))));
          v.scrollX = 0;
        }
        clampView();
      } else if (drag.type === "piano" || drag.type === "create") {
        onPreviewNoteOff(channel.id, drag.pitch);
      } else if (drag.type === "move" || drag.type === "paint") {
        onPreviewNoteOff(channel.id, drag.lastPitch);
      }
      // Remember the length the user just drew or stretched to (FL-style).
      if (drag.type === "create" || drag.type === "resize") {
        const n = notesRef.current.find((m) => m.id === drag.noteId);
        if (n) lastLenRef.current = n.duration_steps;
      }
    }
    dragRef.current = null;
  };

  return (
    <section className="pane piano-roll-window" {...pane.paneProps}>
      <div className="pane-head">
        <div className="pane-title-group">
          <span className="pane-title">Piano roll</span>
          <span className="pane-sub" key={channel?.id ?? "none"}>
            {channel ? channel.name : "No channel"}
          </span>
        </div>

        <div className="edit-toolbar">
          {onTogglePlayPattern && (
            <>
              <button
                className={`icon-btn sm ${isPlayingPattern ? "active" : ""}`}
                onClick={onTogglePlayPattern}
                title={isPlayingPattern ? "Pause pattern" : "Play pattern"}
              >
                {isPlayingPattern ? <Pause size={12} fill="currentColor" /> : <Play size={12} fill="currentColor" />}
              </button>
              {onToggleRecordNotes && (
                <button
                  className={`icon-btn sm ${recordingNotes ? "rec-notes-on" : ""}`}
                  onClick={onToggleRecordNotes}
                  title={recordingNotes ? "Stop recording notes (Shift+N)" : "Record the notes you play into the pattern (Shift+N)"}
                  aria-label="Record notes"
                  aria-pressed={recordingNotes}
                >
                  <Circle size={10} fill="currentColor" />
                </button>
              )}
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

          <label className="tb-select" title="Snap to grid">
            <Magnet size={12} />
            <select value={snapSteps} onChange={(e) => setSnapSteps(Number(e.target.value))}>
              {SNAP_OPTIONS.map((opt) => (
                <option key={opt.label} value={opt.steps}>
                  {opt.label}
                </option>
              ))}
            </select>
          </label>

          <label className="tb-select" title="Highlight a scale on the grid">
            <Music2 size={12} />
            <select
              value={scale.root}
              disabled={scale.id === "off"}
              onChange={(e) => changeScale({ ...scale, root: Number(e.target.value) })}
              aria-label="Scale root note"
            >
              {NOTE_NAMES.map((n, i) => (
                <option key={n} value={i}>
                  {n}
                </option>
              ))}
            </select>
            <select
              value={scale.id}
              onChange={(e) => changeScale({ ...scale, id: e.target.value })}
              aria-label="Scale"
            >
              {SCALES.map((sc) => (
                <option key={sc.id} value={sc.id}>
                  {sc.label}
                </option>
              ))}
            </select>
          </label>

          <button
            className="icon-btn sm"
            onClick={quantize}
            disabled={!channel || notes.length === 0}
            title={selected.size > 0 ? "Quantize selected notes to the grid" : "Quantize all notes to the grid"}
          >
            <AlignStartVertical size={13} />
          </button>
          <button
            ref={toolsBtnRef}
            className={`icon-btn sm ${noteTool ? "active" : ""}`}
            onClick={() => (noteTool ? closeTools() : setNoteTool("chords"))}
            disabled={!channel || notes.length === 0}
            title="Chords, arpeggio, strum and humanize"
            aria-label="Note tools"
            aria-haspopup="dialog"
            aria-expanded={noteTool !== null}
          >
            <WandSparkles size={13} />
          </button>
          {noteTool && channel && (
            <NoteToolsPanel
              anchor={toolsBtnRef.current}
              kind={noteTool}
              onKind={setNoteTool}
              count={selected.size > 0 ? selected.size : notes.length}
              target={selected.size > 0 ? `${pluralNotes(selected.size)} selected` : `all ${pluralNotes(notes.length)}`}
              hasScale={scale.id !== "off"}
              onPreview={setToolPreview}
              onApply={applyTool}
              onClose={closeTools}
            />
          )}
          <button
            className="icon-btn sm"
            onClick={clearNotes}
            disabled={!channel || notes.length === 0}
            title="Clear all notes in this channel"
          >
            <Trash2 size={12} />
          </button>

          <span className="tb-sep" />

          <button className="icon-btn sm" onClick={() => zoomBy(1 / 1.25)} title="Zoom out (Ctrl+wheel)">
            <ZoomOut size={13} />
          </button>
          <button className="icon-btn sm" onClick={() => zoomBy(1.25)} title="Zoom in (Ctrl+wheel)">
            <ZoomIn size={13} />
          </button>

          {selected.size > 0 && (
            <span className="edit-sel-count" key={selected.size}>
              {selected.size} selected
            </span>
          )}
        </div>

        {(onSwitchToPlaylist || onToggleExpand) && (
          <div className="pane-controls">
            {onSwitchToPlaylist && (
              <div className="seg">
                <button onClick={onSwitchToPlaylist} title="Playlist (F5)">
                  Playlist
                </button>
                <button className="active">Piano roll</button>
              </div>
            )}
            {onToggleExpand && (
              <button
                className={`icon-btn sm ${isExpanded ? "active" : ""}`}
                onClick={onToggleExpand}
                title={isExpanded ? "Restore split view (Esc)" : "Expand fullscreen"}
              >
                {isExpanded ? <Minimize2 size={13} /> : <Maximize2 size={13} />}
              </button>
            )}
          </div>
        )}
      </div>

      <div className="piano-canvas-host" ref={containerRef}>
        <canvas
          ref={canvasRef}
          className="piano-canvas"
          onMouseDown={(e) => {
            if (e.button === 1) e.preventDefault();
          }}
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={handlePointerUp}
          onPointerLeave={() => {
            hoverPitchRef.current = null;
            scrollHoverRef.current = null;
          }}
          onContextMenu={(e) => e.preventDefault()}
        />
      </div>
    </section>
  );
};
