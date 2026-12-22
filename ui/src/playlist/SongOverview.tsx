import React, { useEffect, useMemo, useRef } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { SAMPLER_ID, patternLoopSteps, type Channel, type ChannelPattern, type Pattern, type Telemetry } from "../types";
import { PlayheadTrail } from "./playheadTrail";
import "./overview.css";

/** A part of the song, in bars. */
export interface SongRange {
  from: number;
  to: number;
}

/** Marking a part: a new one, or by one of the edges of the one there is. */
export type MarkPhase = "start" | "from" | "to" | "move" | "end";

/** The two edges of the repeated part, to drag. */
export const LoopEdges = () => (
  <>
    <span data-edge="from" title="Drag to change where the repeated part starts · hold Alt for any place" />
    <span data-edge="to" title="Drag to change where the repeated part ends · hold Alt for any place" />
  </>
);

/** The edge of the repeated part that was pressed, if any. */
export const pressedEdge = (e: React.PointerEvent) =>
  e.button === 0 ? ((e.target as HTMLElement).dataset.edge as "from" | "to" | undefined) : undefined;

interface OverviewClip {
  bar: number;
  lengthBars: number;
  track: number;
  patternIndex: number;
  muted?: boolean;
}

interface Props {
  clips: OverviewClip[];
  mutedTracks: Set<number>;
  patterns: Pattern[];
  channels: Channel[];
  /** The pattern that is selected: its clips are brighter. */
  activePattern: number;
  totalBars: number;
  barPx: number;
  minBarPx: number;
  maxBarPx: number;
  /** The playlist this scrolls, and what of its width isn't bars. */
  scrollRef: React.RefObject<HTMLDivElement | null>;
  headerWidth: number;
  telemetryRef: React.MutableRefObject<Telemetry>;
  /** Scrolls so that `leftBar` is the first bar in view. With `grow`, also past the end of the grid. */
  onGo: (leftBar: number, grow: boolean) => void;
  /** Something is held down or let go here. Meanwhile the grid must not shrink. */
  onHold: (held: boolean) => void;
  /** The part of the song that repeats, in bars. */
  loop: SongRange | null;
  /** The right button marks a part to repeat: pressed at a bar, dragged to others, let go. */
  onMark: (phase: MarkPhase, bar: number, exact: boolean) => void;
  /** Zooms so that `leftBar` is the first bar in view. */
  onZoom: (barPx: number, leftBar: number) => void;
}

interface Mark {
  start: number;
  length: number;
  /** 0 at the top of the notes, 1 at the bottom; null for a drum hit. */
  y: number | null;
  strength: number;
}

type Grab = { kind: "mark" } | { kind: "move"; offset: number } | { kind: "left"; right: number } | { kind: "right"; left: number };

const TRAIL_W = 70;

const clamp = (v: number, min: number, max: number) => Math.min(max, Math.max(min, v));

/** Drums written as notes: a sample that is only ever hit at one pitch. */
const isDrum = (t: ChannelPattern, samplers: Set<number>) => samplers.has(t.channel_id) && t.notes.every((n) => n.pitch === t.notes[0].pitch);

/** What a pattern looks like from far away, in steps: notes by pitch, drum hits in a row below. */
function marksOf(tracks: ChannelPattern[], samplers: Set<number>, low: number, high: number): Mark[] {
  return tracks.flatMap((t) => {
    const drum = isDrum(t, samplers);
    return [
      ...t.steps.flatMap((s, i) => (s.active ? [{ start: i, length: 0.8, y: null, strength: s.velocity }] : [])),
      ...t.notes.map((n) => ({
        start: n.start_step,
        length: drum ? 0.8 : n.duration_steps,
        y: drum ? null : clamp(1 - (n.pitch - low) / Math.max(1, high - low), 0, 1),
        strength: n.velocity,
      })),
    ];
  });
}

/**
 * The whole song in small, above the playlist. The box is the part in view: drag it to scroll, drag
 * its sides to zoom, or click anywhere to go there. The arrows go on past the end of the song.
 */
export const SongOverview: React.FC<Props> = ({ clips, mutedTracks, patterns, channels, activePattern, totalBars, barPx, minBarPx, maxBarPx, scrollRef, headerWidth, telemetryRef, loop, onMark, onGo, onHold, onZoom }) => {
  const host = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const head = useRef<HTMLDivElement>(null);
  const grab = useRef<Grab | null>(null);
  const latest = useRef({ totalBars, barPx, onGo, onHold, onZoom });
  latest.current = { totalBars, barPx, onGo, onHold, onZoom };

  const marks = useMemo(() => {
    const audible = new Set(channels.filter((c) => !c.muted).map((c) => c.id));
    const samplers = new Set(channels.filter((c) => c.plugin_id === SAMPLER_ID).map((c) => c.id));
    const used = [...new Set(clips.map((c) => c.patternIndex))].filter((i) => patterns[i]);
    const tracks = new Map(used.map((i) => [i, patterns[i].tracks.filter((t) => audible.has(t.channel_id))]));
    const melodic = [...tracks.values()].flat().filter((t) => !isDrum(t, samplers));
    const pitches = melodic.flatMap((t) => t.notes.map((n) => n.pitch)).sort((a, b) => a - b);
    // A few very low or high notes don't squeeze all the others together.
    const low = pitches[Math.floor(pitches.length * 0.02)] ?? 0;
    const high = pitches[Math.ceil(pitches.length * 0.98) - 1] ?? 127;
    return new Map(used.map((i) => [i, { span: patternLoopSteps(patterns[i]), marks: marksOf(tracks.get(i)!, samplers, low, high) }]));
  }, [patterns, channels, clips]);

  useEffect(() => {
    const el = canvas.current;
    if (!el) return;
    const draw = () => {
      const { clientWidth: w, clientHeight: h } = el;
      const g = el.getContext("2d");
      if (!g || !w || !h) return;
      const scale = window.devicePixelRatio || 1;
      el.width = Math.round(w * scale);
      el.height = Math.round(h * scale);
      g.scale(scale, scale);
      const step = w / (totalBars * 16);
      const [top, notes, drums] = [3, h - 7, h - 5];
      // The selected pattern last, on top of what shares its bars.
      const order = [...clips].sort((a, b) => Number(a.patternIndex === activePattern) - Number(b.patternIndex === activePattern));
      for (const clip of order) {
        const pattern = marks.get(clip.patternIndex);
        if (!pattern) continue;
        const from = clip.bar * 16;
        const length = clip.lengthBars * 16;
        const active = clip.patternIndex === activePattern;
        const quiet = clip.muted || mutedTracks.has(clip.track) ? 0.25 : 1;
        g.globalAlpha = quiet;
        g.fillStyle = active ? "rgba(255, 255, 255, 0.1)" : "rgba(255, 255, 255, 0.045)";
        g.fillRect(from * step, 1, Math.max(1, length * step - 1), h - 2);
        g.fillStyle = active ? "#e2e2e6" : "#8c8c92";
        for (let at = 0; at < length; at += pattern.span) {
          for (const m of pattern.marks) {
            if (at + m.start >= length) continue;
            g.globalAlpha = quiet * (active ? 0.5 + m.strength * 0.5 : 0.3 + m.strength * 0.45);
            const x = (from + at + m.start) * step;
            const width = Math.max(1, Math.min(m.length, length - at - m.start) * step - 0.3);
            if (m.y === null) g.fillRect(x, drums, width, 3);
            else g.fillRect(x, top + m.y * (notes - top - 1.3), width, 1.3);
          }
        }
      }
    };
    draw();
    const size = new ResizeObserver(draw);
    size.observe(el);
    return () => size.disconnect();
  }, [marks, clips, mutedTracks, activePattern, totalBars]);

  /** The bars in view. */
  const view = () => {
    const el = scrollRef.current;
    const { barPx: px } = latest.current;
    return { left: (el?.scrollLeft ?? 0) / px, bars: Math.max(0, (el?.clientWidth ?? 0) - headerWidth) / px };
  };

  // The box and the playhead move without drawing the notes again.
  useEffect(() => {
    let raf = 0;
    const trail = new PlayheadTrail(TRAIL_W);
    const tick = () => {
      raf = requestAnimationFrame(tick);
      const width = host.current?.clientWidth ?? 0;
      if (!box.current || !head.current || !width) return;
      const px = width / latest.current.totalBars;
      const { left, bars } = view();
      const from = Math.min(left * px, width - 8);
      box.current.style.transform = `translateX(${from}px)`;
      box.current.style.width = `${clamp(bars * px, 8, width - from)}px`;
      const t = telemetryRef.current;
      const x = (t.playhead_step / 16) * px;
      head.current.style.transform = `translateX(${x}px)`;
      head.current.hidden = !t.song_mode;
      (head.current.firstElementChild as HTMLElement).style.transform = `scaleX(${trail.next(x, t.is_playing && t.song_mode) / TRAIL_W})`;
    };
    tick();
    return () => cancelAnimationFrame(raf);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [telemetryRef]);

  const go = (bar: number, grow = false) => latest.current.onGo(Math.max(0, bar), grow);

  /** One bar on, to the next bar line. */
  const step = (by: 1 | -1) => go(by > 0 ? Math.floor(view().left + 0.01) + 1 : Math.ceil(view().left - 0.01) - 1, true);

  // An arrow goes one bar, and on and on while it is held.
  const repeat = useRef(0);
  const stopArrow = () => {
    if (!repeat.current) return;
    window.clearTimeout(repeat.current);
    repeat.current = 0;
    latest.current.onHold(false);
  };
  useEffect(() => stopArrow, []);
  const arrow = (by: 1 | -1) => {
    const label = by > 0 ? "One bar to the right, also past the end of the song" : "One bar to the left";
    return (
      <button
        className="song-overview-arrow"
        title={`${label} · hold to go on`}
        aria-label={label}
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          e.currentTarget.setPointerCapture(e.pointerId);
          stopArrow();
          latest.current.onHold(true);
          const again = () => {
            step(by);
            repeat.current = window.setTimeout(again, 45);
          };
          step(by);
          repeat.current = window.setTimeout(again, 350);
        }}
        onPointerUp={stopArrow}
        onPointerCancel={stopArrow}
        // From the keyboard there is no pointer.
        onClick={(e) => e.detail === 0 && step(by)}
      >
        {by > 0 ? <ChevronRight size={14} /> : <ChevronLeft size={14} />}
      </button>
    );
  };

  /** Fits the bars between two points into the playlist, as far as its zoom goes. */
  const fit = (bars: number, leftOf: (shown: number) => number) => {
    const width = view().bars * latest.current.barPx;
    const px = Math.round(clamp(width / Math.max(bars, 0.01), minBarPx, maxBarPx));
    latest.current.onZoom(px, Math.max(0, leftOf(width / px)));
  };

  useEffect(() => {
    const el = host.current;
    if (!el) return;
    // Not passive, so that Ctrl+wheel doesn't zoom the whole page.
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      if (!e.ctrlKey) {
        go(view().left + (e.deltaX + e.deltaY) / latest.current.barPx, true);
        return;
      }
      const { left, bars } = view();
      fit(bars * (e.deltaY < 0 ? 1 / 1.15 : 1.15), (shown) => left + (bars - shown) / 2);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const barAt = (e: React.PointerEvent) => {
    const r = host.current!.getBoundingClientRect();
    return clamp((e.clientX - r.left) / r.width, 0, 1) * latest.current.totalBars;
  };

  const onPointerDown = (e: React.PointerEvent) => {
    if (grab.current || (e.button !== 0 && e.button !== 2)) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    latest.current.onHold(true);
    const at = barAt(e);
    const edge = pressedEdge(e);
    if (edge || e.button === 2) {
      grab.current = { kind: "mark" };
      onMark(edge ?? "start", at, e.altKey);
      return;
    }
    const { left, bars } = view();
    const side = (e.target as HTMLElement).dataset.side;
    if (side === "left") grab.current = { kind: "left", right: left + bars };
    else if (side === "right") grab.current = { kind: "right", left };
    else {
      const inside = at >= left && at <= left + bars;
      if (!inside) go(at - bars / 2);
      grab.current = { kind: "move", offset: inside ? at - left : bars / 2 };
    }
  };

  const onPointerMove = (e: React.PointerEvent) => {
    const g = grab.current;
    if (!g) return;
    const at = barAt(e);
    if (g.kind === "mark") onMark("move", at, e.altKey);
    else if (g.kind === "move") go(at - g.offset);
    else if (g.kind === "right") fit(at - g.left, () => g.left);
    else fit(g.right - at, (shown) => g.right - shown);
  };

  const release = (e: React.PointerEvent) => {
    if (!grab.current) return;
    if (grab.current.kind === "mark") onMark("end", barAt(e), e.altKey);
    grab.current = null;
    latest.current.onHold(false);
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    const { left, bars } = view();
    const end = latest.current.totalBars - bars;
    const to = { ArrowLeft: left - 1, ArrowRight: left + 1, PageUp: left - bars, PageDown: left + bars, Home: 0, End: end }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    e.stopPropagation();
    go(to, e.key !== "End");
  };

  return (
    <div className="song-overview-bar">
      {arrow(-1)}
      <div
        ref={host}
        className="song-overview"
        tabIndex={0}
        role="group"
        aria-label="Song overview: arrow keys scroll the playlist"
        title="The whole song · click or drag to go there · drag the sides of the box to zoom · drag with the right button to repeat a part, then its edges to resize it"
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={release}
        onPointerCancel={release}
        onKeyDown={onKeyDown}
        onContextMenu={(e) => e.preventDefault()}
      >
        <canvas ref={canvas} aria-hidden="true" />
        <div ref={head} className="song-overview-head">
          <span className="playhead-trail" style={{ width: TRAIL_W }} />
        </div>
        <div ref={box} className="song-overview-box">
          <span data-side="left" />
          <span data-side="right" />
        </div>
        {loop && (
          <div className="song-loop" style={{ left: `${(loop.from / totalBars) * 100}%`, width: `${((Math.min(loop.to, totalBars) - loop.from) / totalBars) * 100}%` }}>
            <LoopEdges />
          </div>
        )}
      </div>
      {arrow(1)}
    </div>
  );
};
