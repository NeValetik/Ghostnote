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

/**
 * Miniature of a pattern's contents: one row per channel that has anything in it,
 * step hits as short blocks and piano-roll notes as bars placed by relative pitch.
 * Drawn in step units and stretched to fit, so it scales with the clip.
 */
export const PatternShadow: React.FC<PatternShadowProps> = React.memo(
  ({ pattern, channels, lengthSteps, className }) => {
    const span = patternLoopSteps(pattern);
    const total = lengthSteps ?? span;
    const repeats = Math.max(1, Math.ceil(total / span));

    const rows = useMemo(() => {
      const order = new Map(channels.map((c, i) => [c.id, i]));
      return pattern.tracks
        .filter((t) => t.steps.some((s) => s.active) || t.notes.length > 0)
        .sort((a, b) => (order.get(a.channel_id) ?? 99) - (order.get(b.channel_id) ?? 99))
        .map((t) => {
          const ch = channels.find((c) => c.id === t.channel_id);
          const pitches = t.notes.map((n) => n.pitch);
          return {
            track: t,
            muted: ch?.muted ?? false,
            lo: pitches.length ? Math.min(...pitches) : 0,
            hi: pitches.length ? Math.max(...pitches) : 0,
          };
        });
    }, [pattern, channels]);

    if (rows.length === 0) return <div className={className} />;

    const height = rows.length * ROW;

    return (
      <svg
        className={className}
        viewBox={`0 0 ${total} ${height}`}
        preserveAspectRatio="none"
        aria-hidden
      >
        {Array.from({ length: repeats }, (_, rep) => {
          const offset = rep * span;
          return (
            <g key={rep} transform={`translate(${offset} 0)`}>
              {rows.map(({ track, muted, lo, hi }, rowIdx) => {
                const y0 = rowIdx * ROW;
                const opacity = muted ? 0.3 : 1;
                const range = Math.max(1, hi - lo);
                return (
                  <g key={track.channel_id} opacity={opacity}>
                    {track.steps.map((s, i) =>
                      s.active && offset + i < total ? (
                        <rect
                          key={`s${i}`}
                          x={i + 0.12}
                          y={y0 + 0.7}
                          width={0.76}
                          height={ROW - 1.4}
                          rx={0.2}
                          fillOpacity={0.45 + s.velocity * 0.55}
                        />
                      ) : null
                    )}
                    {track.notes.map((n) => {
                      if (offset + n.start_step >= total) return null;
                      const rel = hi === lo ? 0.5 : (n.pitch - lo) / range;
                      return (
                        <rect
                          key={`n${n.id}`}
                          x={n.start_step + 0.05}
                          y={y0 + 0.6 + (1 - rel) * (ROW - 2.2)}
                          width={Math.max(0.3, Math.min(n.duration_steps, total - offset - n.start_step) - 0.1)}
                          height={1}
                          fillOpacity={0.45 + n.velocity * 0.55}
                        />
                      );
                    })}
                  </g>
                );
              })}
            </g>
          );
        })}
      </svg>
    );
  }
);
PatternShadow.displayName = "PatternShadow";
