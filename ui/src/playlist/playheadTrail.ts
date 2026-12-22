import { getSetting } from "../settings/settings";

const still = typeof matchMedia === "function" ? matchMedia("(prefers-reduced-motion: reduce)") : null;

/**
 * How long the light behind a playhead is, frame by frame: it grows out of the line when the song
 * starts or jumps, and is pulled back in when it stops.
 */
export class PlayheadTrail {
  private x = 0;
  private length = 0;
  private at = 0;

  constructor(private readonly max: number) {}

  /** The length in pixels for a playhead at `x`, which counts from where the bars begin. */
  next(x: number, playing: boolean, now = performance.now()): number {
    const moved = x - this.x;
    const seconds = Math.min(0.1, (now - this.at) / 1000);
    this.x = x;
    this.at = now;
    if (!getSetting("playlist.trail") || !getSetting("appearance.motion") || still?.matches) return (this.length = 0);
    if (moved < 0 || moved > this.max) this.length = 0;
    if (playing) this.length = Math.min(this.max, this.length + this.max * 1.6 * seconds);
    else this.length = this.length < 1 ? 0 : this.length * Math.exp(-7 * seconds);
    // It never reaches back before the first bar.
    return Math.min(this.length, Math.max(0, x));
  }
}
