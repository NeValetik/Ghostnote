import React, { useEffect, useRef, useState } from "react";
import {
  Pencil,
  Paintbrush,
  Eraser,
  Scissors,
  MousePointer2,
  Magnet,
  AlignStartVertical,
  Trash2,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import type { Channel, Pattern, PianoNote, Telemetry } from "../types";
import { isTypingTarget, usePaneFocus } from "../paneFocus";

interface PianoRollProps {
  channel: Channel | undefined;
  pattern: Pattern;
  nextNoteId: number;
  telemetryRef: React.MutableRefObject<Telemetry>;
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

const MIN_PITCH = 36; // C2
const MAX_PITCH = 84; // C6
const KEY_WIDTH = 54;
const RULER_H = 22;
const VEL_LANE_H = 54;
const ROW_H = 16;
const ZOOM_MIN = 1;
const ZOOM_MAX = 8;

const NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const isBlackKey = (midi: number) => [1, 3, 6, 8, 10].includes(midi % 12);
const midiLabel = (midi: number) => `${NOTE_NAMES[midi % 12]}${Math.floor(midi / 12) - 1}`;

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
  | { type: "marquee"; x0: number; y0: number; x1: number; y1: number; base: Set<number> };

export const PianoRoll: React.FC<PianoRollProps> = ({
  channel,
  pattern,
  nextNoteId,
  telemetryRef,
  onUpdateNotes,
  onPreviewNoteOn,
  onPreviewNoteOff,
  onSwitchToPlaylist,
  onSetHint,
  heldNotesRef,
}) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [tool, setTool] = useState<Tool>("draw");
  const [snapSteps, setSnapSteps] = useState<number>(1);
  const pane = usePaneFocus("roll");
  const [selected, setSelected] = useState<Set<number>>(new Set());

  // View + interaction state lives in refs: the canvas redraws every frame and
  // the pointer handlers need the latest values without re-rendering React.
  const viewRef = useRef({ scrollX: 0, scrollY: 180, zoomX: 1 });
  // Pressed keys: when each went down or up, for the glow.
  const pressRef = useRef(new Map<number, { down: boolean; t: number; from: number }>());
  const hoverPitchRef = useRef<number | null>(null);
  const selectedRef = useRef(selected);
  selectedRef.current = selected;
  const notesRef = useRef<PianoNote[]>([]);
  const localIdRef = useRef<number>(nextNoteId);
  const lastLenRef = useRef<number>(1);
  const dragRef = useRef<DragMode | null>(null);
  const numStepsRef = useRef(pattern.num_steps);
  numStepsRef.current = pattern.num_steps;

  const track = channel ? pattern.tracks.find((t) => t.channel_id === channel.id) : undefined;
  const notes = track?.notes ?? [];
  notesRef.current = notes;
  if (nextNoteId > localIdRef.current) {
    localIdRef.current = nextNoteId;
  }

  // Selection is per channel.
  useEffect(() => {
    setSelected(new Set());
  }, [channel?.id]);

  const totalGridH = (MAX_PITCH - MIN_PITCH + 1) * ROW_H;

  // --- Geometry -------------------------------------------------------------
  const getLayout = () => {
    const canvas = canvasRef.current;
    const w = canvas ? canvas.clientWidth : 800;
    const h = canvas ? canvas.clientHeight : 320;
    const gridW = Math.max(120, w - KEY_WIDTH);
    const gridH = Math.max(80, h - RULER_H - VEL_LANE_H);
    const stepW = (gridW / Math.max(1, numStepsRef.current)) * viewRef.current.zoomX;
    return { w, h, gridW, gridH, stepW, contentW: stepW * numStepsRef.current };
  };

  const clampView = () => {
    const v = viewRef.current;
    const { gridW, gridH, contentW } = getLayout();
    v.scrollX = Math.max(0, Math.min(Math.max(0, contentW - gridW), v.scrollX));
    v.scrollY = Math.max(0, Math.min(Math.max(0, totalGridH - gridH), v.scrollY));
  };

  const xToStep = (x: number, stepW: number) => (x - KEY_WIDTH + viewRef.current.scrollX) / stepW;
  const stepToX = (s: number, stepW: number) => KEY_WIDTH + s * stepW - viewRef.current.scrollX;
  const yToPitch = (y: number) => {
    const row = Math.floor((y - RULER_H + viewRef.current.scrollY) / ROW_H);
    return Math.max(MIN_PITCH, Math.min(MAX_PITCH, MAX_PITCH - row));
  };
  const pitchToY = (pitch: number) => RULER_H + (MAX_PITCH - pitch) * ROW_H - viewRef.current.scrollY;

  const snapFloor = (val: number) => Math.floor(val / snapSteps) * snapSteps;
  const snapRound = (val: number) => Math.round(val / snapSteps) * snapSteps;

  // --- Renderer ---------------------------------------------------------------
  useEffect(() => {
    let raf = 0;

    const render = () => {
      const canvas = canvasRef.current;
      const container = containerRef.current;
      const ctx = canvas?.getContext("2d");
      if (canvas && container && ctx) {
        const dpr = window.devicePixelRatio || 1;
        const cw = Math.max(100, container.clientWidth);
        const ch = Math.max(140, container.clientHeight);
        if (canvas.width !== Math.floor(cw * dpr) || canvas.height !== Math.floor(ch * dpr)) {
          canvas.width = Math.floor(cw * dpr);
          canvas.height = Math.floor(ch * dpr);
        }
        clampView();

        ctx.save();
        ctx.scale(dpr, dpr);

        const numSteps = pattern.num_steps;
        const gridW = cw - KEY_WIDTH;
        const gridH = ch - RULER_H - VEL_LANE_H;
        const stepW = (gridW / Math.max(1, numSteps)) * viewRef.current.zoomX;
        const hoverPitch = hoverPitchRef.current;
        const sel = selectedRef.current;

        // Keys held right now: typed on the computer keyboard for this channel, or clicked.
        const now = performance.now();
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
          if (midi >= MIN_PITCH && midi <= MAX_PITCH && (y < RULER_H || y + ROW_H > ch - VEL_LANE_H)) {
            viewRef.current.scrollY += y - (RULER_H + (ch - RULER_H - VEL_LANE_H) / 2);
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
        const [cr, cg, cb] = channel?.color ?? [154, 140, 236];
        const noteFill = "#9a8cec";

        ctx.fillStyle = "#1a1a20";
        ctx.fillRect(0, 0, cw, ch);

        // 1. Grid (clipped)
        ctx.save();
        ctx.beginPath();
        ctx.rect(KEY_WIDTH, RULER_H, gridW, gridH);
        ctx.clip();

        for (let pitch = MIN_PITCH; pitch <= MAX_PITCH; pitch++) {
          const y = pitchToY(pitch);
          if (y + ROW_H < RULER_H || y > RULER_H + gridH) continue;
          ctx.fillStyle = hoverPitch === pitch ? "#2a283d" : isBlackKey(pitch) ? "#1c1c22" : "#222229";
          ctx.fillRect(KEY_WIDTH, y, gridW, ROW_H);
          const g = glow.get(pitch);
          if (g) {
            // The played note's row lights faintly, so you see where it would go.
            ctx.fillStyle = `rgba(${cr},${cg},${cb},${0.13 * g})`;
            ctx.fillRect(KEY_WIDTH, y, gridW, ROW_H);
          }
          ctx.fillStyle = pitch % 12 === 0 ? "#3a3a45" : "#17171c";
          ctx.fillRect(KEY_WIDTH, y + ROW_H - 1, gridW, 1);
        }

        // Out-of-pattern area beyond the last step
        const endX = stepToX(numSteps, stepW);
        if (endX < cw) {
          ctx.fillStyle = "rgba(0,0,0,0.25)";
          ctx.fillRect(endX, RULER_H, cw - endX, gridH);
        }

        const subDivs = Math.max(1, Math.round(1 / snapSteps));
        const lineEvery = Math.max(1, snapSteps);
        for (let i = 0; i <= numSteps * subDivs; i++) {
          const stepPos = i / subDivs;
          if (stepPos % lineEvery > 1e-4 && stepPos % 4 > 1e-4) continue;
          const x = stepToX(stepPos, stepW);
          if (x < KEY_WIDTH - 1 || x > cw) continue;
          const isBar = Math.abs(stepPos % 16) < 1e-4;
          const isBeat = Math.abs(stepPos % 4) < 1e-4;
          const isStep = Math.abs(stepPos % 1) < 1e-4;
          ctx.fillStyle = isBar ? "#4a4a56" : isBeat ? "#363640" : isStep ? "#2a2a32" : "#24242b";
          ctx.fillRect(Math.round(x), RULER_H, 1, gridH);
        }

        // Notes
        const curNotes = notesRef.current;
        for (const n of curNotes) {
          const x = stepToX(n.start_step, stepW) + 1;
          const w = Math.max(6, n.duration_steps * stepW - 2);
          const y = pitchToY(n.pitch) + 1;
          const h = ROW_H - 2;
          if (y + h < RULER_H || y > RULER_H + gridH || x > cw || x + w < KEY_WIDTH) continue;
          const isSel = sel.has(n.id);

          ctx.globalAlpha = isSel ? 1 : 0.55 + n.velocity * 0.45;
          ctx.fillStyle = isSel ? "#b8aef5" : noteFill;
          ctx.beginPath();
          ctx.roundRect(x, y, w, h, 3);
          ctx.fill();
          ctx.globalAlpha = 1;
          ctx.strokeStyle = isSel ? "#ececf1" : "rgba(0,0,0,0.35)";
          ctx.lineWidth = 1;
          ctx.stroke();

          if (w >= 26) {
            ctx.fillStyle = "rgba(13,13,16,0.8)";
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
          ctx.fillStyle = "rgba(154,140,236,0.12)";
          ctx.fillRect(mx, my, mw, mh);
          ctx.strokeStyle = "rgba(184,174,245,0.7)";
          ctx.strokeRect(mx + 0.5, my + 0.5, mw, mh);
        }

        // Playhead
        const t = telemetryRef.current;
        const phX = stepToX(t.playhead_step % numSteps, stepW);
        ctx.fillStyle = t.is_playing ? "rgba(178,168,242,0.9)" : "rgba(178,168,242,0.3)";
        ctx.fillRect(phX, RULER_H, 1, gridH);
        ctx.restore();

        // 2. Keyboard (clipped)
        ctx.save();
        ctx.beginPath();
        ctx.rect(0, RULER_H, KEY_WIDTH, gridH);
        ctx.clip();
        for (let pitch = MIN_PITCH; pitch <= MAX_PITCH; pitch++) {
          const y = pitchToY(pitch);
          if (y + ROW_H < RULER_H || y > RULER_H + gridH) continue;
          const black = isBlackKey(pitch);
          const hov = hoverPitch === pitch;
          ctx.fillStyle = black ? (hov ? "#433d5e" : "#202026") : hov ? "#565078" : "#3a3a43";
          ctx.fillRect(0, y, KEY_WIDTH - 1, ROW_H - 1);
          const g = glow.get(pitch);
          if (g) {
            // Pressed: the key fills with the channel's colour and shows the note's name.
            ctx.fillStyle = `rgba(${cr},${cg},${cb},${0.9 * g})`;
            ctx.fillRect(0, y, KEY_WIDTH - 1, ROW_H - 1);
            ctx.fillStyle = `rgba(255,255,255,${0.5 * g})`;
            ctx.fillRect(KEY_WIDTH - 3, y, 2, ROW_H - 1);
            ctx.fillStyle = `rgba(18,16,28,${g})`;
            ctx.font = "600 9.5px Inter, system-ui, sans-serif";
            ctx.fillText(midiLabel(pitch), 6, y + ROW_H - 4);
            continue;
          }
          if (pitch % 12 === 0) {
            ctx.fillStyle = "#a4a4b0";
            ctx.font = "500 9.5px Inter, system-ui, sans-serif";
            ctx.fillText(midiLabel(pitch), 6, y + ROW_H - 4);
          }
        }
        ctx.restore();

        // 3. Ruler
        ctx.fillStyle = "#1a1a20";
        ctx.fillRect(0, 0, cw, RULER_H);
        ctx.fillStyle = "rgba(255,255,255,0.08)";
        ctx.fillRect(0, RULER_H - 1, cw, 1);
        ctx.save();
        ctx.beginPath();
        ctx.rect(KEY_WIDTH, 0, gridW, RULER_H);
        ctx.clip();
        ctx.font = "500 9.5px Inter, system-ui, sans-serif";
        const labelEvery = stepW * 4 < 28 ? 16 : 4;
        for (let s = 0; s < numSteps; s += labelEvery) {
          const x = stepToX(s, stepW);
          const bar = Math.floor(s / 16) + 1;
          const beat = Math.floor((s % 16) / 4) + 1;
          ctx.fillStyle = s % 16 === 0 ? "#b0b0bc" : "#686874";
          ctx.fillText(s % 16 === 0 ? `${bar}` : `${bar}.${beat}`, x + 4, 14);
        }
        ctx.fillStyle = noteFill;
        ctx.beginPath();
        ctx.roundRect(phX - 3, RULER_H - 7, 7, 6, 2);
        ctx.fill();
        ctx.restore();

        // 4. Velocity lane
        const velTop = RULER_H + gridH;
        ctx.fillStyle = "#16161b";
        ctx.fillRect(0, velTop, cw, VEL_LANE_H);
        ctx.fillStyle = "rgba(255,255,255,0.08)";
        ctx.fillRect(0, velTop, cw, 1);
        ctx.fillStyle = "#686874";
        ctx.font = "500 9.5px Inter, system-ui, sans-serif";
        ctx.fillText("VEL", 16, velTop + 30);
        ctx.save();
        ctx.beginPath();
        ctx.rect(KEY_WIDTH, velTop, gridW, VEL_LANE_H);
        ctx.clip();
        for (const n of curNotes) {
          const x = stepToX(n.start_step, stepW) + 4;
          const barH = Math.max(4, n.velocity * (VEL_LANE_H - 12));
          const y = velTop + VEL_LANE_H - 4 - barH;
          const isSel = sel.has(n.id);
          ctx.fillStyle = isSel ? "rgba(184,174,245,0.7)" : "rgba(148,134,232,0.5)";
          ctx.fillRect(x + 1.5, y, 2, barH);
          ctx.fillStyle = isSel ? "#b8aef5" : noteFill;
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

  // --- Wheel: scroll, Shift = horizontal, Ctrl = zoom (non-passive so we can stop page zoom)
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const v = viewRef.current;
      if (e.ctrlKey) {
        const rect = canvas.getBoundingClientRect();
        const { stepW } = getLayout();
        const anchor = (e.clientX - rect.left - KEY_WIDTH + v.scrollX) / stepW;
        v.zoomX = Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, v.zoomX * (e.deltaY < 0 ? 1.15 : 1 / 1.15)));
        const next = getLayout().stepW;
        v.scrollX = anchor * next - (e.clientX - rect.left - KEY_WIDTH);
      } else if (e.shiftKey) {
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

  // --- Note edit helpers ----------------------------------------------------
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

  const quantize = () => {
    const targets = selected.size > 0 ? selected : null;
    commit(
      notesRef.current.map((n) => {
        if (targets && !targets.has(n.id)) return n;
        const start = Math.max(0, Math.min(pattern.num_steps - snapSteps, snapRound(n.start_step)));
        const dur = Math.max(snapSteps, snapRound(n.duration_steps));
        return { ...n, start_step: start, duration_steps: Math.min(pattern.num_steps - start, dur) };
      })
    );
    onSetHint(`Quantized ${targets ? targets.size : notesRef.current.length} notes to ${SNAP_OPTIONS.find((o) => o.steps === snapSteps)?.label}`);
  };

  const zoomBy = (factor: number) => {
    const v = viewRef.current;
    const { gridW, stepW } = getLayout();
    const center = (v.scrollX + gridW / 2) / stepW;
    v.zoomX = Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, v.zoomX * factor));
    v.scrollX = center * getLayout().stepW - gridW / 2;
    clampView();
  };

  // Keyboard (while this panel is focused): Ctrl+A, Delete / Ctrl+Delete, Esc, and arrows
  // transpose / nudge the selection.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (isTypingTarget(e) || !pane.focusedRef.current) return;
      if (!channel) return;
      const sel = selectedRef.current;

      if ((e.ctrlKey || e.metaKey) && e.code === "KeyA") {
        e.preventDefault();
        setSelected(new Set(notesRef.current.map((n) => n.id)));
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
      const stepMove = dStep * snapSteps;
      commit(
        notesRef.current.map((n) =>
          sel.has(n.id)
            ? {
                ...n,
                pitch: Math.max(MIN_PITCH, Math.min(MAX_PITCH, n.pitch + pitchMove)),
                start_step: Math.max(0, Math.min(pattern.num_steps - n.duration_steps, n.start_step + stepMove)),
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
      start_step: start,
      duration_steps: Math.min(len, pattern.num_steps - start),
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

  const updateCursor = (canvas: HTMLCanvasElement, x: number, y: number, stepW: number, velTop: number) => {
    let cursor = "default";
    if (x < KEY_WIDTH || y < RULER_H) cursor = "default";
    else if (y >= velTop) cursor = "ns-resize";
    else {
      const hit = hitTestNote(x, y, stepW);
      if (tool === "draw" || tool === "select") {
        cursor = hit ? (hit.isResizeEdge ? "ew-resize" : "grab") : tool === "draw" ? "crosshair" : "default";
      } else if (tool === "paint") cursor = "copy";
      else if (tool === "delete") cursor = "not-allowed";
      else if (tool === "slice") cursor = hit ? "col-resize" : "default";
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
    const { gridH, stepW } = getLayout();
    const velTop = RULER_H + gridH;

    if (y >= velTop && x >= KEY_WIDTH) {
      dragRef.current = { type: "velocity" };
      editVelocityAt(x, y, velTop, stepW);
      return;
    }
    if (x < KEY_WIDTH && y >= RULER_H && y < velTop) {
      const pitch = yToPitch(y);
      dragRef.current = { type: "piano", pitch };
      onPreviewNoteOn(channel.id, pitch, 0.85);
      onSetHint(`Audition ${channel.name} — ${midiLabel(pitch)}`);
      return;
    }
    if (y < RULER_H || y >= velTop || x < KEY_WIDTH) return;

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
        const cut = snapRound(step);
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
        const start = Math.max(0, Math.min(pattern.num_steps - len, Math.floor(step / len) * len));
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
          } else {
            const ids = selected.has(hit.note.id) ? selected : new Set([hit.note.id]);
            startMove(hit.note, x, stepW, ids);
          }
        } else {
          const pitch = yToPitch(y);
          const len = lastLenRef.current;
          const start = Math.max(0, Math.min(pattern.num_steps - snapSteps, snapFloor(step)));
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
    const { gridH, stepW } = getLayout();
    const velTop = RULER_H + gridH;

    hoverPitchRef.current = y >= RULER_H && y < velTop && x >= 0 ? yToPitch(y) : null;
    updateCursor(e.currentTarget, x, y, stepW, velTop);

    const drag = dragRef.current;
    if (!drag) return;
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
        if (x < KEY_WIDTH || y < RULER_H || y >= velTop) return;
        const pitch = yToPitch(y);
        const len = lastLenRef.current;
        const start = Math.max(0, Math.min(pattern.num_steps - len, Math.floor(step / len) * len));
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
        const dur = Math.max(snapSteps, snapRound(step - drag.anchorStep));
        commit(
          notesRef.current.map((n) =>
            n.id === drag.noteId ? { ...n, duration_steps: Math.min(pattern.num_steps - n.start_step, dur) } : n
          )
        );
        return;
      }

      case "resize": {
        commit(
          notesRef.current.map((n) => {
            if (n.id !== drag.noteId) return n;
            const dur = Math.max(snapSteps, snapRound(step - n.start_step));
            return { ...n, duration_steps: Math.min(pattern.num_steps - n.start_step, dur) };
          })
        );
        return;
      }

      case "move": {
        const dStep = snapRound(step - drag.anchorStep);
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
              start_step: Math.max(0, Math.min(pattern.num_steps - n.duration_steps, o.start + dStep)),
            };
          })
        );
      }
    }
  };

  const handlePointerUp = () => {
    const drag = dragRef.current;
    if (drag && channel) {
      if (drag.type === "piano" || drag.type === "create") {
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

          <button
            className="icon-btn sm"
            onClick={quantize}
            disabled={!channel || notes.length === 0}
            title={selected.size > 0 ? "Quantize selected notes to the grid" : "Quantize all notes to the grid"}
          >
            <AlignStartVertical size={13} />
          </button>
          <button
            className="icon-btn sm"
            onClick={() => {
              commit([]);
              setSelected(new Set());
            }}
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

        {onSwitchToPlaylist && (
          <div className="pane-controls">
            <div className="seg">
              <button onClick={onSwitchToPlaylist} title="Playlist (F5)">
                Playlist
              </button>
              <button className="active">Piano roll</button>
            </div>
          </div>
        )}
      </div>

      <div className="piano-canvas-host" ref={containerRef}>
        <canvas
          ref={canvasRef}
          className="piano-canvas"
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={handlePointerUp}
          onPointerLeave={() => {
            hoverPitchRef.current = null;
          }}
          onContextMenu={(e) => e.preventDefault()}
        />
      </div>
    </section>
  );
};
