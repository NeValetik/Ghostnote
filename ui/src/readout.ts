/**
 * Numbers that change while you drag must not change the layout around them (9.0 becoming 10.0
 * is one character wider). Pad each readout to the widest value it can show, and show it in a
 * monospace face with `white-space: pre` (see `.readout`).
 */

/** Pads with spaces on the left so the text is at least `width` characters. */
export const padReadout = (text: string, width: number): string => text.padStart(width, " ");

/** The length of the longest text `format` produces for values across `min`..`max`. */
export function readoutWidth(min: number, max: number, format: (v: number) => string): number {
  let width = 0;
  const steps = 48;
  for (let i = 0; i <= steps; i++) {
    width = Math.max(width, format(min + ((max - min) * i) / steps).length);
  }
  return width;
}
