/**
 * Ghostnote Soft Clip's transfer curve. Mirrors `soft_clip_curve` in
 * `crates/plugins-builtin/src/effects.rs`: keep the two in sync.
 */
export const SOFT_CLIP_ID = "org.depeche.fx.softclip";

export const dbToGain = (db: number) => Math.pow(10, db / 20);

/** Where the curve starts to bend, as a linear level. `knee` is 0..1. */
export const softClipKneeStart = (ceiling: number, knee: number) =>
  ceiling * (1 - 0.95 * Math.min(1, Math.max(0, knee)));

/** Level out for level `x` in (after drive). `ceiling` is linear, `knee` is 0..1. */
export function softClipCurve(x: number, ceiling: number, knee: number): number {
  const t = softClipKneeStart(ceiling, knee);
  const a = Math.abs(x);
  if (a <= t) return x;
  const w = ceiling - t;
  const y = w <= 1e-6 ? ceiling : t + w * Math.tanh((a - t) / w);
  return x < 0 ? -y : y;
}
