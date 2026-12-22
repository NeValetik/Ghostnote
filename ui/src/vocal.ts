import type { EffectSlot, ParamInfo, PluginDescriptor, VocalChain } from "./types";

/** Built-in effects made for the voice, in the order they are usually chained. */
export const GATE_ID = "org.depeche.fx.gate";
export const TUNE_ID = "org.depeche.fx.tune";
export const HARMONY_ID = "org.depeche.fx.harmony";
export const STRIP_ID = "org.depeche.fx.vocal_strip";
export const DEESSER_ID = "org.depeche.fx.deesser";
export const DOUBLER_ID = "org.depeche.fx.doubler";

const VOCAL_IDS = [TUNE_ID, HARMONY_ID, STRIP_ID, DEESSER_ID, GATE_ID, DOUBLER_ID];

export const isVocalFx = (id: string) => VOCAL_IDS.includes(id);
/** Sorted for menus: the ones people look for first. */
export const byVocalOrder = (a: { id: string }, b: { id: string }) => VOCAL_IDS.indexOf(a.id) - VOCAL_IDS.indexOf(b.id);

/** The ready-made chain on a mixer track, if its first effects are one. */
export const currentChain = (effects: (EffectSlot | null)[] | undefined, chains: VocalChain[]): VocalChain | null =>
  chains.find((c) => c.effects.every((name, i) => effects?.[i]?.name === name)) ?? null;

const NOTES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/** "A3 +12" for a MIDI note with a fraction. */
export function noteName(midi: number, cents = true): string {
  const n = Math.round(midi);
  const off = Math.round((midi - n) * 100);
  const name = `${NOTES[((n % 12) + 12) % 12]}${Math.floor(n / 12) - 1}`;
  return cents && off !== 0 ? `${name} ${off > 0 ? "+" : "−"}${Math.abs(off)}` : name;
}

/* ---- the browser preview, which has no audio engine ---- */

type Row = [name: string, unit: string, min: number, max: number, def: number];

const KEYS = NOTES.join("|");
const SCALES = "Chromatic|Major|Minor|Harmonic minor|Major pentatonic|Minor pentatonic|Blues";
const PARTS =
  "Off|Octave down|6th below|5th below|4th below|3rd below|Unison|3rd above|4th above|5th above|6th above|Octave above";
const VOICES = "Low|Medium|High";

const effect = (id: string, name: string, rows: Row[]): PluginDescriptor => ({
  id,
  name,
  vendor: "Ghostnote",
  version: "1.0.0",
  category: "Effect",
  format: "builtin",
  is_external: false,
  loadable: true,
  path: null,
  params: rows.map(([n, unit, min, max, default_value], i): ParamInfo => ({ id: i, name: n, unit, min, max, default_value })),
});

/** Mirrors `crates/plugins-builtin/src/vocal`. */
export const MOCK_VOCAL_FX: PluginDescriptor[] = [
  effect(TUNE_ID, "Ghostnote Tune", [
    ["Key", KEYS, 0, 11, 0],
    ["Scale", SCALES, 0, 6, 0],
    ["Speed", "ms", 0, 400, 30],
    ["Amount", "%", 0, 100, 100],
    ["Humanize", "%", 0, 100, 20],
    ["Transpose", "st", -12, 12, 0],
    ["Formant", "st", -7, 7, 0],
    ["Fine tune", "ct", -50, 50, 0],
    ["Voice", VOICES, 0, 2, 1],
  ]),
  effect(HARMONY_ID, "Ghostnote Harmony", [
    ["Key", KEYS, 0, 11, 0],
    ["Scale", "Chromatic|Major|Minor|Harmonic minor", 0, 3, 1],
    ["Voice 1", PARTS, 0, 11, 7],
    ["Level 1", "%", 0, 100, 55],
    ["Voice 2", PARTS, 0, 11, 9],
    ["Level 2", "%", 0, 100, 40],
    ["Voice 3", PARTS, 0, 11, 0],
    ["Level 3", "%", 0, 100, 40],
    ["Spread", "%", 0, 100, 70],
    ["Lead", "%", 0, 100, 100],
    ["Singer", VOICES, 0, 2, 1],
  ]),
  effect(DOUBLER_ID, "Vocal Doubler", [
    ["Detune", "ct", 0, 40, 11],
    ["Delay", "ms", 5, 60, 20],
    ["Width", "%", 0, 100, 90],
    ["Doubles", "%", 0, 100, 45],
  ]),
  effect(DEESSER_ID, "De-Esser", [
    ["Frequency", "Hz", 3000, 10000, 4800],
    ["Sensitivity", "%", 0, 100, 50],
    ["Reduction", "dB", 0, 24, 9],
    ["Listen", "Off|On", 0, 1, 0],
  ]),
  effect(GATE_ID, "Noise Gate", [
    ["Threshold", "dB", -80, 0, -45],
    ["Reduction", "dB", 0, 80, 40],
    ["Attack", "ms", 0.1, 50, 1.5],
    ["Hold", "ms", 0, 500, 150],
    ["Release", "ms", 5, 1000, 180],
  ]),
  effect(STRIP_ID, "Vocal Strip", [
    ["Low cut", "Hz", 20, 300, 90],
    ["Body", "dB", -12, 12, 0],
    ["Presence", "dB", -12, 12, 2.5],
    ["Air", "dB", -12, 12, 2],
    ["Compress", "%", 0, 100, 40],
    ["Warmth", "%", 0, 100, 15],
    ["Output", "dB", -12, 12, 0],
  ]),
];

/** The preview has no reverb or echo, so its chains leave them out. */
export const MOCK_VOCAL_CHAINS: VocalChain[] = [
  { id: "clean", name: "Clean", about: "Clear and even, no pitch correction", effects: ["Noise Gate", "Vocal Strip", "De-Esser"] },
  {
    id: "natural",
    name: "In tune, natural",
    about: "Gentle correction that keeps slides and vibrato",
    effects: ["Noise Gate", "Ghostnote Tune", "Vocal Strip", "De-Esser"],
  },
  {
    id: "rock",
    name: "Rock and metal",
    about: "Pressed, gritty and doubled, to stand up to loud guitars",
    effects: ["Noise Gate", "Ghostnote Tune", "Vocal Strip", "De-Esser", "Vocal Doubler"],
  },
  {
    id: "choir",
    name: "Wide chorus",
    about: "Backing voices in the song's key around the singer",
    effects: ["Noise Gate", "Ghostnote Tune", "Ghostnote Harmony", "Vocal Strip", "De-Esser", "Vocal Doubler"],
  },
];
