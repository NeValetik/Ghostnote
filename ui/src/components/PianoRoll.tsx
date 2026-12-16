import React, { useEffect, useRef, useState } from "react";
import { Trash2 } from "lucide-react";
import type { Channel, Pattern, PianoNote, Telemetry } from "../types";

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
}

const MIN_PITCH = 36; // C2
const MAX_PITCH = 84; // C6
const KEY_WIDTH = 54;
const RULER_H = 22;
const VEL_LANE_H = 54;
const ROW_H = 16;

const NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const isBlackKey = (midi: number) => [1, 3, 6, 8, 10].includes(midi % 12);
const midiLabel = (midi: number) => `${NOTE_NAMES[midi % 12]}${Math.floor(midi / 12) - 1}`;

type SnapOption = { label: string; steps: number };
const SNAP_OPTIONS: SnapOption[] = [
  { label: "1/4", steps: 4 },
  { label: "1/8", steps: 2 },
  { label: "1/16", steps: 1 },
  { label: "1/32", steps: 0.5 },
];

type DragMode =
  | { type: "create"; noteId: number; anchorStep: number; pitch: number }
  | { type: "move"; noteId: number; grabOffsetStep: number; lastPitch: number }
  | { type: "resize"; noteId: number }
  | { type: "piano"; pitch: number }
  | { type: "velocity" };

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
}) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [snapSteps, setSnapSteps] = useState<number>(1);
  const [scrollY, setScrollY] = useState<number>(180); // start centered around C3-C5
  const [hoverPitch, setHoverPitch] = useState<number | null>(null);
  const notesRef = useRef<PianoNote[]>([]);
  const localIdRef = useRef<number>(nextNoteId);
  const dragRef = useRef<DragMode | null>(null);

  const track = channel ? pattern.tracks.find((t) => t.channel_id === channel.id) : undefined;
  const notes = track?.notes ?? [];
  notesRef.current = notes;
  if (nextNoteId > localIdRef.current) {
    localIdRef.current = nextNoteId;
  }

  const totalRows = MAX_PITCH - MIN_PITCH + 1;
  const totalGridH = totalRows * ROW_H;

  // Helpers to convert between canvas coordinates and (step, pitch)
  const getLayout = () => {
    const canvas = canvasRef.current;
    const w = canvas ? canvas.clientWidth : 800;
    const h = canvas ? canvas.clientHeight : 320;
    const gridW = Math.max(120, w - KEY_WIDTH);
    const gridH = Math.max(80, h - RULER_H - VEL_LANE_H);
    const stepW = gridW / Math.max(1, pattern.num_steps);
    return { w, h, gridW, gridH, stepW };
  };

  const clampScroll = (sy: number) => {
    const { gridH } = getLayout();
    return Math.max(0, Math.min(Math.max(0, totalGridH - gridH), sy));
  };

  const yToPitch = (y: number) => {
    const row = Math.floor((y - RULER_H + scrollY) / ROW_H);
    return Math.max(MIN_PITCH, Math.min(MAX_PITCH, MAX_PITCH - row));
  };

  const pitchToY = (pitch: number) => RULER_H + (MAX_PITCH - pitch) * ROW_H - scrollY;

  const snapFloor = (val: number) => Math.floor(val / snapSteps) * snapSteps;
  const snapRound = (val: number) => Math.round(val / snapSteps) * snapSteps;

  // 60 FPS Canvas Renderer
  useEffect(() => {
    let raf = 0;

    const render = () => {
      const canvas = canvasRef.current;
      const container = containerRef.current;
      if (canvas && container) {
        const dpr = window.devicePixelRatio || 1;
        const cw = Math.max(100, container.clientWidth);
        const ch = Math.max(140, container.clientHeight);
        if (canvas.width !== Math.floor(cw * dpr) || canvas.height !== Math.floor(ch * dpr)) {
          canvas.width = Math.floor(cw * dpr);
          canvas.height = Math.floor(ch * dpr);
        }

        const ctx = canvas.getContext("2d");
        if (ctx) {
          ctx.save();
          ctx.scale(dpr, dpr);

          const gridW = cw - KEY_WIDTH;
          const gridH = ch - RULER_H - VEL_LANE_H;
          const stepW = gridW / Math.max(1, pattern.num_steps);
          const noteFill = "#9a8cec";
          const noteDark = "rgba(0,0,0,0.35)";

          // Background
          ctx.fillStyle = "#1a1a20";
          ctx.fillRect(0, 0, cw, ch);

          // 1. Piano Roll Grid (clipped)
          ctx.save();
          ctx.beginPath();
          ctx.rect(KEY_WIDTH, RULER_H, gridW, gridH);
          ctx.clip();

          // Pitch rows
          for (let pitch = MIN_PITCH; pitch <= MAX_PITCH; pitch++) {
            const y = pitchToY(pitch);
            if (y + ROW_H < RULER_H || y > RULER_H + gridH) continue;
            ctx.fillStyle = isBlackKey(pitch) ? "#1c1c22" : "#222229";
            if (hoverPitch === pitch) {
              ctx.fillStyle = "#2a283d";
            }
            ctx.fillRect(KEY_WIDTH, y, gridW, ROW_H);

            // Row separator (stronger line under C)
            ctx.fillStyle = pitch % 12 === 0 ? "#3a3a45" : "#17171c";
            ctx.fillRect(KEY_WIDTH, y + ROW_H - 1, gridW, 1);
          }

          // Vertical beat/step grid lines
          const subDivs = Math.max(1, Math.round(1 / snapSteps));
          const totalLines = pattern.num_steps * subDivs;
          for (let i = 0; i <= totalLines; i++) {
            const stepPos = i / subDivs;
            const x = KEY_WIDTH + stepPos * stepW;
            const isBar = Math.abs(stepPos % 16) < 1e-4;
            const isBeat = Math.abs(stepPos % 4) < 1e-4;
            const isStep = Math.abs(stepPos % 1) < 1e-4;
            ctx.fillStyle = isBar
              ? "#4a4a56"
              : isBeat
                ? "#363640"
                : isStep
                  ? "#2a2a32"
                  : "#24242b";
            ctx.fillRect(Math.round(x), RULER_H, 1, gridH);
          }

          // Notes
          const curNotes = notesRef.current;
          for (const n of curNotes) {
            const x = KEY_WIDTH + n.start_step * stepW + 1;
            const w = Math.max(6, n.duration_steps * stepW - 2);
            const y = pitchToY(n.pitch) + 1;
            const h = ROW_H - 2;
            if (y + h < RULER_H || y > RULER_H + gridH) continue;

            // Body — opacity follows velocity
            ctx.globalAlpha = 0.55 + n.velocity * 0.45;
            ctx.fillStyle = noteFill;
            ctx.beginPath();
            ctx.roundRect(x, y, w, h, 3);
            ctx.fill();
            ctx.globalAlpha = 1;

            // Subtle top highlight & dark border
            ctx.strokeStyle = noteDark;
            ctx.lineWidth = 1;
            ctx.stroke();

            // Pitch label inside wide notes
            if (w >= 26) {
              ctx.fillStyle = "rgba(13,13,16,0.8)";
              ctx.font = "500 9.5px Inter, system-ui, sans-serif";
              ctx.fillText(midiLabel(n.pitch), x + 5, y + h - 3.5);
            }
          }

          // Playhead line
          const t = telemetryRef.current;
          const phX = KEY_WIDTH + (t.playhead_step % pattern.num_steps) * stepW;
          ctx.fillStyle = t.is_playing ? "rgba(178,168,242,0.9)" : "rgba(178,168,242,0.3)";
          ctx.fillRect(phX, RULER_H, 1, gridH);

          ctx.restore();

          // 2. Left Piano Keyboard (clipped)
          ctx.save();
          ctx.beginPath();
          ctx.rect(0, RULER_H, KEY_WIDTH, gridH);
          ctx.clip();

          for (let pitch = MIN_PITCH; pitch <= MAX_PITCH; pitch++) {
            const y = pitchToY(pitch);
            if (y + ROW_H < RULER_H || y > RULER_H + gridH) continue;
            const black = isBlackKey(pitch);
            const isC = pitch % 12 === 0;
            const activeHover = hoverPitch === pitch;

            ctx.fillStyle = black
              ? activeHover
                ? "#433d5e"
                : "#202026"
              : activeHover
                ? "#565078"
                : "#3a3a43";
            ctx.fillRect(0, y, KEY_WIDTH - 1, ROW_H - 1);

            if (isC) {
              ctx.fillStyle = "#a4a4b0";
              ctx.font = "500 9.5px Inter, system-ui, sans-serif";
              ctx.fillText(midiLabel(pitch), 6, y + ROW_H - 4);
            }
          }
          ctx.restore();

          // 3. Top Ruler
          ctx.fillStyle = "#1a1a20";
          ctx.fillRect(0, 0, cw, RULER_H);
          ctx.fillStyle = "rgba(255,255,255,0.08)";
          ctx.fillRect(0, RULER_H - 1, cw, 1);

          ctx.font = "500 9.5px Inter, system-ui, sans-serif";
          for (let s = 0; s < pattern.num_steps; s += 4) {
            const x = KEY_WIDTH + s * stepW;
            const bar = Math.floor(s / 16) + 1;
            const beat = Math.floor((s % 16) / 4) + 1;
            ctx.fillStyle = s % 16 === 0 ? "#b0b0bc" : "#686874";
            ctx.fillText(s % 16 === 0 ? `${bar}` : `${bar}.${beat}`, x + 4, 14);
          }

          // Ruler playhead marker
          ctx.fillStyle = "#9a8cec";
          ctx.beginPath();
          ctx.roundRect(phX - 3, RULER_H - 7, 7, 6, 2);
          ctx.fill();

          // 4. Bottom Velocity Lane
          const velTop = RULER_H + gridH;
          ctx.fillStyle = "#16161b";
          ctx.fillRect(0, velTop, cw, VEL_LANE_H);
          ctx.fillStyle = "rgba(255,255,255,0.08)";
          ctx.fillRect(0, velTop, cw, 1);
          ctx.fillStyle = "#686874";
          ctx.font = "500 9.5px Inter, system-ui, sans-serif";
          ctx.fillText("VEL", 16, velTop + 30);

          for (const n of curNotes) {
            const x = KEY_WIDTH + n.start_step * stepW + 4;
            const barH = Math.max(4, n.velocity * (VEL_LANE_H - 12));
            const y = velTop + VEL_LANE_H - 4 - barH;
            ctx.fillStyle = "rgba(148,134,232,0.5)";
            ctx.fillRect(x + 1.5, y, 2, barH);
            ctx.fillStyle = noteFill;
            ctx.beginPath();
            ctx.arc(x + 2.5, y, 3, 0, Math.PI * 2);
            ctx.fill();
          }

          ctx.restore();
        }
      }
      raf = requestAnimationFrame(render);
    };

    raf = requestAnimationFrame(render);
    return () => cancelAnimationFrame(raf);
  }, [channel, pattern.num_steps, snapSteps, scrollY, hoverPitch, telemetryRef]);

  const getLocalPos = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    return { x: e.clientX - rect.left, y: e.clientY - rect.top };
  };

  const hitTestNote = (x: number, y: number, stepW: number) => {
    for (let i = notesRef.current.length - 1; i >= 0; i--) {
      const n = notesRef.current[i];
      const nx = KEY_WIDTH + n.start_step * stepW;
      const nw = Math.max(8, n.duration_steps * stepW);
      const ny = pitchToY(n.pitch);
      if (x >= nx && x <= nx + nw && y >= ny && y <= ny + ROW_H) {
        const isResizeEdge = x >= nx + nw - Math.min(8, nw * 0.35);
        return { note: n, isResizeEdge };
      }
    }
    return null;
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (!channel) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    const { x, y } = getLocalPos(e);
    const { gridH, stepW } = getLayout();
    const velTop = RULER_H + gridH;

    // Velocity lane edit
    if (y >= velTop && x >= KEY_WIDTH) {
      dragRef.current = { type: "velocity" };
      editVelocityAt(x, y, velTop, stepW);
      return;
    }

    // Left piano keyboard audition
    if (x < KEY_WIDTH && y >= RULER_H && y < velTop) {
      const pitch = yToPitch(y);
      dragRef.current = { type: "piano", pitch };
      onPreviewNoteOn(channel.id, pitch, 0.85);
      onSetHint(`Audition ${channel.name} — ${midiLabel(pitch)}`);
      return;
    }

    if (y < RULER_H || y >= velTop || x < KEY_WIDTH) return;

    const hit = hitTestNote(x, y, stepW);

    // Right-click deletes note
    if (e.button === 2) {
      if (hit) {
        onUpdateNotes(
          channel.id,
          notesRef.current.filter((n) => n.id !== hit.note.id)
        );
      }
      return;
    }

    if (e.button !== 0) return;

    if (hit) {
      onPreviewNoteOn(channel.id, hit.note.pitch, hit.note.velocity);
      if (hit.isResizeEdge) {
        dragRef.current = { type: "resize", noteId: hit.note.id };
      } else {
        const clickStep = (x - KEY_WIDTH) / stepW;
        dragRef.current = {
          type: "move",
          noteId: hit.note.id,
          grabOffsetStep: clickStep - hit.note.start_step,
          lastPitch: hit.note.pitch,
        };
      }
    } else {
      const pitch = yToPitch(y);
      const step = Math.max(0, Math.min(pattern.num_steps - snapSteps, snapFloor((x - KEY_WIDTH) / stepW)));
      const newNote: PianoNote = {
        id: localIdRef.current++,
        pitch,
        start_step: step,
        duration_steps: snapSteps,
        velocity: 0.85,
      };
      onUpdateNotes(channel.id, [...notesRef.current, newNote]);
      onPreviewNoteOn(channel.id, pitch, 0.85);
      dragRef.current = { type: "create", noteId: newNote.id, anchorStep: step, pitch };
    }
  };

  const editVelocityAt = (x: number, y: number, velTop: number, stepW: number) => {
    if (!channel) return;
    const targetStep = (x - KEY_WIDTH) / stepW;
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
    if (closestId !== null) {
      onUpdateNotes(
        channel.id,
        notesRef.current.map((n) => (n.id === closestId ? { ...n, velocity: newVel } : n))
      );
    }
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (!channel) return;
    const { x, y } = getLocalPos(e);
    const { gridH, stepW } = getLayout();
    const velTop = RULER_H + gridH;

    if (y >= RULER_H && y < velTop) {
      setHoverPitch(yToPitch(y));
    } else {
      setHoverPitch(null);
    }

    const drag = dragRef.current;
    if (!drag) return;

    if (drag.type === "velocity") {
      editVelocityAt(x, y, velTop, stepW);
      return;
    }

    if (drag.type === "piano") {
      const pitch = yToPitch(y);
      if (pitch !== drag.pitch) {
        onPreviewNoteOff(channel.id, drag.pitch);
        onPreviewNoteOn(channel.id, pitch, 0.85);
        drag.pitch = pitch;
      }
      return;
    }

    const stepAtCursor = (x - KEY_WIDTH) / stepW;

    if (drag.type === "create") {
      const dur = Math.max(snapSteps, snapRound(stepAtCursor - drag.anchorStep));
      onUpdateNotes(
        channel.id,
        notesRef.current.map((n) =>
          n.id === drag.noteId
            ? { ...n, duration_steps: Math.min(pattern.num_steps - n.start_step, dur) }
            : n
        )
      );
    } else if (drag.type === "resize") {
      onUpdateNotes(
        channel.id,
        notesRef.current.map((n) => {
          if (n.id !== drag.noteId) return n;
          const dur = Math.max(snapSteps, snapRound(stepAtCursor - n.start_step));
          return { ...n, duration_steps: Math.min(pattern.num_steps - n.start_step, dur) };
        })
      );
    } else if (drag.type === "move") {
      const pitch = yToPitch(y);
      const start = Math.max(
        0,
        Math.min(pattern.num_steps - 0.25, snapRound(stepAtCursor - drag.grabOffsetStep))
      );
      if (pitch !== drag.lastPitch) {
        onPreviewNoteOff(channel.id, drag.lastPitch);
        onPreviewNoteOn(channel.id, pitch, 0.85);
        drag.lastPitch = pitch;
      }
      onUpdateNotes(
        channel.id,
        notesRef.current.map((n) =>
          n.id === drag.noteId ? { ...n, pitch, start_step: start } : n
        )
      );
    }
  };

  const handlePointerUp = () => {
    const drag = dragRef.current;
    if (drag && channel) {
      if (drag.type === "piano") {
        onPreviewNoteOff(channel.id, drag.pitch);
      } else if (drag.type === "create") {
        onPreviewNoteOff(channel.id, drag.pitch);
      } else if (drag.type === "move") {
        onPreviewNoteOff(channel.id, drag.lastPitch);
      }
    }
    dragRef.current = null;
  };

  const handleWheel = (e: React.WheelEvent) => {
    e.preventDefault();
    setScrollY((prev) => clampScroll(prev + e.deltaY * 0.55));
  };

  return (
    <section className="pane piano-roll-window">
      <div className="pane-head">
        <div className="pane-title-group">
          <span className="pane-title">Piano roll</span>
          <span className="pane-sub" key={channel?.id ?? "none"}>
            {channel ? `${channel.name} · ${notes.length} notes` : "No channel selected"}
          </span>
        </div>

        <div className="pane-controls">
          <span className="mini-lbl">SNAP</span>
          <div className="seg">
            {SNAP_OPTIONS.map((opt) => (
              <button
                key={opt.label}
                className={snapSteps === opt.steps ? "active" : ""}
                onClick={() => setSnapSteps(opt.steps)}
              >
                {opt.label}
              </button>
            ))}
          </div>

          {channel && notes.length > 0 && (
            <button
              className="icon-btn sm"
              onClick={() => onUpdateNotes(channel.id, [])}
              title="Clear all notes in this channel"
            >
              <Trash2 size={12} />
            </button>
          )}
          {onSwitchToPlaylist && (
            <div className="seg">
              <button onClick={onSwitchToPlaylist} title="Playlist (F5)">
                Playlist
              </button>
              <button className="active">Piano roll</button>
            </div>
          )}
        </div>
      </div>

      <div className="piano-canvas-host" ref={containerRef}>
        <canvas
          ref={canvasRef}
          className="piano-canvas"
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={handlePointerUp}
          onPointerLeave={() => setHoverPitch(null)}
          onWheel={handleWheel}
          onContextMenu={(e) => e.preventDefault()}
        />
      </div>
    </section>
  );
};
