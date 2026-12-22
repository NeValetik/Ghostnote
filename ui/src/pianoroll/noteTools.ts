import type { PianoNote } from "../types";

/** Tools that turn notes into other notes. New notes have id 0; the piano roll gives them real ones. */

export const CHORDS = [
  { id: "scale-triad", label: "In the scale", steps: null, count: 3 },
  { id: "scale-seventh", label: "In the scale, with 7th", steps: null, count: 4 },
  { id: "major", label: "Major", steps: [0, 4, 7] },
  { id: "minor", label: "Minor", steps: [0, 3, 7] },
  { id: "power", label: "Power chord", steps: [0, 7, 12] },
  { id: "sus2", label: "Sus2", steps: [0, 2, 7] },
  { id: "sus4", label: "Sus4", steps: [0, 5, 7] },
  { id: "major7", label: "Major 7", steps: [0, 4, 7, 11] },
  { id: "minor7", label: "Minor 7", steps: [0, 3, 7, 10] },
  { id: "dominant7", label: "7", steps: [0, 4, 7, 10] },
  { id: "octave", label: "Octave", steps: [0, 12] },
] as const;
export type ChordId = (typeof CHORDS)[number]["id"];

/** Semitones from C of the notes in a scale. */
export interface Scale {
  root: number;
  steps: number[];
}

export type ArpOrder = "up" | "down" | "updown" | "random";

export type NoteTool =
  | { kind: "chords"; chord: ChordId; inversion: number }
  | { kind: "arp"; order: ArpOrder; rate: number; octaves: number; gate: number; seed: number }
  | { kind: "strum"; amount: number; from: "low" | "high" }
  | { kind: "humanize"; timing: number; velocity: number; seed: number };

export const DEFAULT_TOOLS: { [K in NoteTool["kind"]]: Extract<NoteTool, { kind: K }> } = {
  chords: { kind: "chords", chord: "minor", inversion: 0 },
  arp: { kind: "arp", order: "up", rate: 1, octaves: 1, gate: 0.9, seed: 1 },
  strum: { kind: "strum", amount: 0.25, from: "low" },
  humanize: { kind: "humanize", timing: 0.15, velocity: 0.15, seed: 1 },
};

export interface ToolLimits {
  minPitch: number;
  maxPitch: number;
  /** Notes start before this step. */
  endStep: number;
  scale: Scale | null;
}

const EPS = 1e-3;

/** The same numbers for the same seed, so a preview is what Apply writes. */
function random(seed: number): () => number {
  let a = (seed * 0x9e3779b1) >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Intervals of the chord on this note. In a scale: every other note of it, from the nearest one down. */
function chordSteps(id: ChordId, pitch: number, scale: Scale | null): number[] {
  const chord = CHORDS.find((c) => c.id === id)!;
  if (chord.steps) return [...chord.steps];
  const steps = scale?.steps.length ? scale.steps : [0, 2, 4, 5, 7, 9, 11];
  const root = scale?.steps.length ? scale.root : 0;
  const within = (((pitch - root) % 12) + 12) % 12;
  const degree = steps.filter((s) => s <= within).length - 1;
  const at = (d: number) => steps[d % steps.length] + 12 * Math.floor(d / steps.length);
  // The note itself stays, even one that isn't in the scale.
  return Array.from({ length: chord.count }, (_, i) => (i === 0 ? 0 : at(degree + i * 2) - within));
}

function invert(steps: number[], inversion: number): number[] {
  const out = [...steps];
  for (let i = 0; i < inversion && i < steps.length - 1; i++) out.push(out.shift()! + 12);
  return out;
}

/** Notes that sound together: those that begin at (almost) the same time. */
function chordsOf(notes: PianoNote[]): PianoNote[][] {
  const groups: PianoNote[][] = [];
  for (const n of [...notes].sort((a, b) => a.start_step - b.start_step || a.pitch - b.pitch)) {
    const last = groups[groups.length - 1];
    if (last && n.start_step - last[0].start_step < 0.25) last.push(n);
    else groups.push([n]);
  }
  return groups;
}

function chords(notes: PianoNote[], tool: Extract<NoteTool, { kind: "chords" }>, limits: ToolLimits): PianoNote[] {
  const out: PianoNote[] = [];
  for (const n of notes) {
    const pitches = invert(chordSteps(tool.chord, n.pitch, limits.scale), tool.inversion).map((s) => n.pitch + s).filter((p) => p >= limits.minPitch && p <= limits.maxPitch);
    // Never lose the note itself, even where no chord fits.
    if (pitches.length === 0) pitches.push(n.pitch);
    pitches.forEach((pitch, i) => {
      if (out.some((o) => o.pitch === pitch && Math.abs(o.start_step - n.start_step) < EPS)) return;
      out.push({ ...n, id: i === 0 ? n.id : 0, pitch });
    });
  }
  return out;
}

function arp(notes: PianoNote[], tool: Extract<NoteTool, { kind: "arp" }>, limits: ToolLimits): PianoNote[] {
  const rnd = random(tool.seed);
  const groups = chordsOf(notes);
  return groups.flatMap((group, g) => {
    const start = group[0].start_step;
    const next = groups[g + 1]?.[0].start_step ?? Infinity;
    const end = Math.min(next, limits.endStep, Math.max(...group.map((n) => n.start_step + n.duration_steps)));
    const up = Array.from({ length: tool.octaves }, (_, o) => group.map((n) => ({ ...n, pitch: n.pitch + 12 * o })).filter((n) => o === 0 || n.pitch <= limits.maxPitch))
      .flat()
      .sort((a, b) => a.pitch - b.pitch)
      .filter((n, i, all) => n.pitch !== all[i - 1]?.pitch);
    if (up.length === 0) return [];
    const order = tool.order === "down" ? [...up].reverse() : tool.order === "updown" ? [...up, ...up.slice(1, -1).reverse()] : up;
    const out: PianoNote[] = [];
    for (let i = 0; start + i * tool.rate < end - EPS; i++) {
      const src = tool.order === "random" ? up[Math.floor(rnd() * up.length)] : order[i % order.length];
      const at = start + i * tool.rate;
      out.push({ ...src, id: 0, start_step: at, duration_steps: Math.max(0.1, Math.min(tool.rate * tool.gate, end - at)) });
    }
    return out;
  });
}

function strum(notes: PianoNote[], tool: Extract<NoteTool, { kind: "strum" }>, limits: ToolLimits): PianoNote[] {
  return chordsOf(notes).flatMap((group) => {
    const start = group[0].start_step;
    const sorted = [...group].sort((a, b) => (tool.from === "low" ? a.pitch - b.pitch : b.pitch - a.pitch));
    return sorted.map((n, i) => {
      const at = Math.min(start + i * tool.amount, limits.endStep - 0.1);
      return { ...n, start_step: at, duration_steps: Math.max(0.1, n.start_step + n.duration_steps - at) };
    });
  });
}

function humanize(notes: PianoNote[], tool: Extract<NoteTool, { kind: "humanize" }>, limits: ToolLimits): PianoNote[] {
  const rnd = random(tool.seed);
  return notes.map((n) => {
    const [t, v] = [rnd() * 2 - 1, rnd() * 2 - 1];
    return {
      ...n,
      start_step: Math.max(0, Math.min(limits.endStep - 0.1, n.start_step + t * tool.timing)),
      velocity: Math.max(0.05, Math.min(1, n.velocity * (1 + v * tool.velocity))),
    };
  });
}

/** What the tool makes of these notes. */
export function runNoteTool(tool: NoteTool, notes: PianoNote[], limits: ToolLimits): PianoNote[] {
  switch (tool.kind) {
    case "chords":
      return chords(notes, tool, limits);
    case "arp":
      return arp(notes, tool, limits);
    case "strum":
      return strum(notes, tool, limits);
    case "humanize":
      return humanize(notes, tool, limits);
  }
}
