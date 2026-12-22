/** Notes as [start in seconds, frequency]. */
const TUNES = {
  // B5, E6, G#6: up, and finished.
  done: [
    [0, 987.77],
    [0.1, 1318.51],
    [0.2, 1661.22],
  ],
  // E4, C4: down, and lower, so the two can't be mixed up.
  failed: [
    [0, 329.63],
    [0.18, 261.63],
  ],
} as const;

const RING = 0.9;

/** Draws the sound into any audio context, from `at` on. */
export function drawExportSound(ctx: BaseAudioContext, kind: keyof typeof TUNES, at: number) {
  const out = ctx.createGain();
  out.gain.value = 0.16;
  out.connect(ctx.destination);
  for (const [start, freq] of TUNES[kind]) {
    // A soft bell: the note, and a quieter partial that fades faster.
    for (const [ratio, level, ring] of [
      [1, 1, RING],
      [2.76, 0.18, RING * 0.3],
    ]) {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      const from = at + start;
      osc.frequency.value = freq * ratio;
      gain.gain.setValueAtTime(0, from);
      gain.gain.linearRampToValueAtTime(level, from + 0.006);
      gain.gain.exponentialRampToValueAtTime(0.0005, from + ring);
      osc.connect(gain).connect(out);
      osc.start(from);
      osc.stop(from + ring + 0.02);
    }
  }
}

/** A short sound for the end of an export, through the system's output. */
export function playExportSound(kind: keyof typeof TUNES) {
  try {
    const ctx = new AudioContext();
    drawExportSound(ctx, kind, ctx.currentTime + 0.05);
    setTimeout(() => void ctx.close(), 2500);
  } catch {
    /* no sound output: the notice says it too */
  }
}
