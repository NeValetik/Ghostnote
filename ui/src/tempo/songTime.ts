/**
 * Tempo and time-signature changes: where in time a place in the song is, and where its bars are.
 *
 * Places are stored the way clips are, in whole notes ("places" here; the project calls them
 * bars): 16 steps each, whatever the tempo and the signature. Only what is shown, and what things
 * snap to, follows the signature. The engine has the same rules in `crates/engine/src/tempo.rs`.
 */
import type { Project, Signature, TimeChange } from "../types";

export const MIN_BPM = 40;
export const MAX_BPM = 260;
export const FOUR_FOUR: Signature = { beats: 4, unit: 4 };

type Timed = Pick<Project, "bpm" | "time_changes">;

const EPS = 1e-6;
const NONE: TimeChange[] = [];

export const clampBpm = (bpm: number) => Math.max(MIN_BPM, Math.min(MAX_BPM, bpm));

/** In order, one at a place, without those that change nothing. */
export function cleanChanges(changes: TimeChange[]): TimeChange[] {
  const out: TimeChange[] = [];
  for (const c of [...changes].sort((a, b) => a.bar - b.bar)) {
    const clean: TimeChange = { id: c.id, bar: c.bar };
    if (c.bpm != null && c.bar > 0) clean.bpm = clampBpm(c.bpm);
    if (c.signature) clean.signature = c.signature;
    if (clean.bpm == null && !clean.signature) continue;
    const last = out[out.length - 1];
    if (last?.bar === clean.bar) Object.assign(last, { ...clean, id: last.id });
    else out.push(clean);
  }
  return out;
}

export class SongTime {
  private readonly parts: { at: number; secs: number; bpm: number }[];

  constructor(bpm: number, changes: TimeChange[]) {
    this.parts = [{ at: 0, secs: 0, bpm }];
    for (const c of changes) {
      if (c.bpm != null && c.bar > 0 && c.bpm !== this.bpmAt(c.bar)) this.parts.push({ at: c.bar, secs: this.secs(c.bar), bpm: c.bpm });
    }
  }

  get constant() {
    return this.parts.length === 1;
  }

  /** The slowest and the fastest tempo before a place. */
  range(end: number): [number, number] {
    const all = this.parts.filter((p) => p.at === 0 || p.at < end).map((p) => p.bpm);
    return [Math.min(...all), Math.max(...all)];
  }

  bpmAt(place: number): number {
    return this.part((p) => p.at <= place).bpm;
  }

  /** Seconds from the start of the song. */
  secs(place: number): number {
    const p = this.part((q) => q.at <= place);
    return p.secs + ((place - p.at) * 240) / p.bpm;
  }

  place(secs: number): number {
    const p = this.part((q) => q.secs <= secs);
    return p.at + ((secs - p.secs) * p.bpm) / 240;
  }

  private part(before: (p: { at: number; secs: number }) => boolean) {
    let found = this.parts[0];
    for (const p of this.parts) if (before(p)) found = p;
    return found;
  }
}

export const barLength = (s: Signature) => s.beats / s.unit;
export const barSteps = (s: Signature) => (16 * s.beats) / s.unit;
/** Steps that belong together to the eye: a beat, or the three eighths of a 6/8 beat. */
export const beatGroup = (s: Signature) => (s.unit === 8 && s.beats % 3 === 0 ? 6 : 16 / s.unit);
export const signatureText = (s: Signature) => `${s.beats}/${s.unit}`;

/** Bars of one signature. */
export interface GridPart {
  at: number;
  /** Length of a bar, in whole notes. */
  len: number;
  /** The number of the first bar, from 0. */
  first: number;
  signature: Signature;
}

export class SongGrid {
  readonly parts: GridPart[];

  constructor(changes: TimeChange[]) {
    this.parts = [{ at: 0, len: 1, first: 0, signature: FOUR_FOUR }];
    for (const { bar, signature } of changes) {
      if (!signature) continue;
      const part = { at: bar, len: barLength(signature), signature };
      if (bar === 0) {
        this.parts = [{ ...part, first: 0 }];
        continue;
      }
      // A change begins a new bar, even in the middle of one.
      const last = this.parts[this.parts.length - 1];
      this.parts.push({ ...part, first: last.first + Math.ceil((bar - last.at) / last.len - EPS) });
    }
  }

  /** Whether every bar is a whole note. */
  get plain() {
    return this.parts.every((p) => p.len === 1 && Number.isInteger(p.at));
  }

  part(place: number): GridPart {
    let found = this.parts[0];
    for (const p of this.parts) if (p.at <= place + EPS) found = p;
    return found;
  }

  /** The start of the bar at a place. */
  floor(place: number): number {
    const p = this.part(place);
    return p.at + Math.max(0, Math.floor((place - p.at) / p.len + EPS)) * p.len;
  }

  /** The start of the bar after the one at a place. */
  next(place: number): number {
    const p = this.part(place);
    const after = this.parts[this.parts.indexOf(p) + 1];
    const end = this.floor(place) + p.len;
    return after && after.at < end + EPS ? after.at : end;
  }

  round(place: number): number {
    const [from, to] = [this.floor(place), this.next(place)];
    return place - from < to - place ? from : to;
  }

  /** Like `floor`, for steps of several bars. */
  tile(place: number, len: number): number {
    const p = this.part(place);
    return p.at + Math.max(0, Math.floor((place - p.at) / len + EPS)) * len;
  }

  /** The number of the bar at a place, from 0. */
  index(place: number): number {
    const p = this.part(place);
    return p.first + Math.max(0, Math.floor((place - p.at) / p.len + EPS));
  }

  /** Where a bar starts, by its number from 0. */
  at(index: number): number {
    let found = this.parts[0];
    for (const p of this.parts) if (p.first <= index) found = p;
    const after = this.parts[this.parts.indexOf(found) + 1];
    return Math.min(found.at + (index - found.first) * found.len, after?.at ?? Infinity);
  }

  /** A place as shown: "5", or "5.25" inside a bar. */
  label(place: number): string {
    const inside = (place - this.floor(place)) / this.part(place).len;
    return inside < EPS ? `${this.index(place) + 1}` : (this.index(place) + 1 + inside).toFixed(2);
  }

  /** Every bar that starts before `end`. */
  bars(end: number): { at: number; width: number; index: number; major: boolean }[] {
    const out = [];
    for (let i = 0; i < this.parts.length; i++) {
      const p = this.parts[i];
      const stop = Math.min(end, this.parts[i + 1]?.at ?? Infinity);
      for (let n = 0; p.at + n * p.len < stop - EPS; n++) {
        const at = p.at + n * p.len;
        out.push({ at, width: Math.min(p.len, stop - at), index: p.first + n, major: n % 4 === 0 });
      }
    }
    return out;
  }

  /** How many bars there are up to a place. */
  count(end: number): number {
    const from = this.floor(end);
    return this.index(end) + (end - from) / this.part(end).len;
  }

  /** Bar, beat and tick of a step, from 0. */
  position(step: number): { bar: number; beat: number; tick: number } {
    const place = step / 16;
    const p = this.part(place);
    const inside = Math.max(0, step - this.floor(place) * 16);
    const beat = 16 / p.signature.unit;
    return { bar: this.index(place), beat: Math.floor(inside / beat + EPS), tick: Math.max(0, Math.floor((inside % beat) * 24)) };
  }
}

// The same objects for the same changes, so that effects depending on them don't run for nothing.
const times = new WeakMap<TimeChange[], SongTime & { from?: number }>();
const grids = new WeakMap<TimeChange[], SongGrid>();

export function songTime(p: Timed): SongTime {
  const changes = p.time_changes ?? NONE;
  const known = times.get(changes);
  if (known?.from === p.bpm) return known;
  const time = Object.assign(new SongTime(p.bpm, changes), { from: p.bpm });
  times.set(changes, time);
  return time;
}

export function songGrid(p: Pick<Project, "time_changes">): SongGrid {
  const changes = p.time_changes ?? NONE;
  const grid = grids.get(changes) ?? new SongGrid(changes);
  grids.set(changes, grid);
  return grid;
}

/** The signature a pattern is played in: where it is first on the playlist, or else the song's first. */
export function patternSignature(p: Pick<Project, "time_changes" | "arrangement">, pattern: number): Signature {
  const starts = p.arrangement.filter((c) => c.pattern === pattern).map((c) => c.bar);
  return songGrid(p).part(starts.length > 0 ? Math.min(...starts) : 0).signature;
}

/** The change whose tempo is heard at a place; null is the song's own. */
export const tempoChangeAt = (p: Timed, place: number): TimeChange | null =>
  (p.time_changes ?? NONE).filter((c) => c.bpm != null && c.bar <= place + EPS).pop() ?? null;
