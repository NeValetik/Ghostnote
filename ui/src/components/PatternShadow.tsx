import React, { useMemo } from "react";
import { patternLoopSteps, type Channel, type Pattern } from "../types";

interface PatternShadowProps {
  pattern: Pattern;
  channels: Channel[];
  /** Steps to cover; the pattern repeats to fill it. Defaults to one pass. */
  lengthSteps?: number;
  className?: string;
}

const ROW = 4;

/** Loud notes are brighter, in this many steps. */
const SHADES = 6;

/**
 * Miniature of a pattern's contents: one row per channel that has anything in it,
 * step hits as short blocks and piano-roll notes as bars placed by relative pitch.
 * Drawn in step units and stretched to fit, so it scales with the clip.
 *
 * All notes of one brightness are a single path. With an element for each note a song has many
 * thousands of them, and zooming the playlist has to lay out every one again.
 */
export const PatternShadow: React.FC<PatternShadowProps> = React.memo(
  ({ pattern, channels, lengthSteps, className }) => {
    const total = lengthSteps ?? patternLoopSteps(pattern);

    const { height, paths } = useMemo(() => {
      const span = patternLoopSteps(pattern);
      const order = new Map(channels.map((c, i) => [c.id, i]));
      const muted = new Set(channels.filter((c) => c.muted).map((c) => c.id));
      const rows = pattern.tracks
        .filter((t) => t.steps.some((s) => s.active) || t.notes.length > 0)
        .sort((a, b) => (order.get(a.channel_id) ?? 99) - (order.get(b.channel_id) ?? 99));
      const shades = new Map<number, string[]>();
      const add = (quiet: boolean, velocity: number, x: number, y: number, width: number, height: number) => {
        const level = Math.round(Math.min(1, Math.max(0, velocity)) * SHADES) / SHADES;
        const opacity = (0.45 + level * 0.55) * (quiet ? 0.3 : 1);
        const list = shades.get(opacity) ?? [];
        shades.set(opacity, list);
        list.push(`M${x.toFixed(2)} ${y.toFixed(2)}h${width.toFixed(2)}v${height.toFixed(2)}h${(-width).toFixed(2)}z`);
      };
      rows.forEach((track, row) => {
        const y0 = row * ROW;
        const quiet = muted.has(track.channel_id);
        const pitches = track.notes.map((n) => n.pitch);
        const lo = Math.min(...pitches);
        const hi = Math.max(...pitches);
        for (let offset = 0; offset < total; offset += span) {
          track.steps.forEach((s, i) => {
            if (s.active && offset + i < total) add(quiet, s.velocity, offset + i + 0.12, y0 + 0.7, 0.76, ROW - 1.4);
          });
          for (const n of track.notes) {
            const left = total - offset - n.start_step;
            if (left <= 0) continue;
            const rel = hi === lo ? 0.5 : (n.pitch - lo) / (hi - lo);
            const width = Math.max(0.3, Math.min(n.duration_steps, left) - 0.1);
            add(quiet, n.velocity, offset + n.start_step + 0.05, y0 + 0.6 + (1 - rel) * (ROW - 2.2), width, 1);
          }
        }
      });
      return { height: rows.length * ROW, paths: [...shades].map(([opacity, d]) => ({ opacity, d: d.join("") })) };
    }, [pattern, channels, total]);

    if (height === 0) return <div className={className} />;

    return (
      <svg className={className} viewBox={`0 0 ${total} ${height}`} preserveAspectRatio="none" aria-hidden>
        {paths.map(({ opacity, d }) => (
          <path key={opacity} d={d} fillOpacity={opacity} />
        ))}
      </svg>
    );
  }
);
PatternShadow.displayName = "PatternShadow";
