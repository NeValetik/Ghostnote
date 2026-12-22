/** A clip as far as fades go. Everything is in bars. */
export interface Fading {
  id: number;
  bar: number;
  lengthBars: number;
  fadeIn: number;
  fadeOut: number;
}

export type FadeSide = "in" | "out";

/** The shortest a clip can get, and the most of a neighbour that has to stay uncovered. */
export const MIN_CLIP = 1 / 16;

const same = (a: number, b: number) => Math.abs(a - b) < 1e-6;
const end = (c: Fading) => c.bar + c.lengthBars;

/** Fades never reach further than their clip. */
export function clampFades<T extends Fading>(c: T): T {
  const [fadeIn, fadeOut] = [Math.min(c.fadeIn, c.lengthBars), Math.min(c.fadeOut, c.lengthBars)];
  return fadeIn === c.fadeIn && fadeOut === c.fadeOut ? c : { ...c, fadeIn, fadeOut };
}

/** A fade dragged to `bars`: it stops at the other one. */
export function setFade<T extends Fading>(c: T, side: FadeSide, bars: number): T {
  const other = side === "in" ? c.fadeOut : c.fadeIn;
  const value = Math.max(0, Math.min(c.lengthBars - other, bars));
  return side === "in" ? { ...c, fadeIn: value } : { ...c, fadeOut: value };
}

/** What a clip's edge was dragged from: the clip, and the sound next to that edge. */
export interface EdgeStart<T> {
  self: T;
  neighbour: T | null;
}

/**
 * The clips after an edge of one was dragged. Where it lies over the sound next to it, both fade
 * across the overlap; dragged back, that crossfade goes away and other fades return.
 */
export function crossfade<T extends Fading>(clips: T[], start: EdgeStart<T>, side: FadeSide): T[] {
  const now = clips.find((c) => c.id === start.self.id);
  const near = start.neighbour && clips.find((c) => c.id === start.neighbour!.id);
  if (!now) return clips;
  const overlap = (self: Fading, next: Fading) => (side === "out" ? end(self) - next.bar : end(next) - self.bar);
  const [mine, theirs] = side === "out" ? (["fadeOut", "fadeIn"] as const) : (["fadeIn", "fadeOut"] as const);
  const before = start.neighbour ? overlap(start.self, start.neighbour) : 0;
  const crossed = !!start.neighbour && before > 0 && same(start.self[mine], before) && same(start.neighbour[theirs], before);
  const over = near ? overlap(now, near) : 0;
  const value = (own: number) => (over > 1e-6 ? over : crossed ? 0 : own);
  return clips.map((c) => {
    if (c.id === now.id) return clampFades({ ...c, [mine]: value(start.self[mine]) });
    if (near && c.id === near.id) return clampFades({ ...c, [theirs]: value(start.neighbour![theirs]) });
    return c;
  });
}
