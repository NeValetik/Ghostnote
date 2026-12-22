import { songTime } from "./tempo/songTime";
import { allTracks, canConnect, effectsOf, freeTrack, isFed } from "./routing";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { DEPECHE_EQ_ID, MIXER_INSERTS, SAMPLER_ID, patternLoopSteps, stretchRatio } from "./types";
import { SOFT_CLIP_ID } from "./softClip";
import { MOCK_VOCAL_CHAINS, MOCK_VOCAL_FX } from "./vocal";

const MOCK_DEVICE = "Browser Preview (WebAudio)";
import { automatedValue } from "./automation";
import type {
  PluginFolder,
  PluginFolders,
  ArrangementClip,
  AutomationClip,
  AudioInput,
  AudioOutputs,
  BrowserNode,
  ExportDone,
  ExportOptions,
  InitialState,
  InputSettings,
  MixerInsert,
  PianoNote,
  Pattern,
  PluginDescriptor, MidiControl, SongMarker, TimeChange,
  Project,
  RecordRequest,
  Recorded,
  RescanResult,
  SampleStretch,
  Telemetry,
  VocalChain,
} from "./types";


export interface PluginKey {
  channel_id: number;
  code: string;
  down: boolean;
  repeat: boolean;
}

export const isTauri =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

// ---------------------------------------------------------------------------
// WebAudio sample preview + waveform peaks (works in both Tauri and Browser preview)
// ---------------------------------------------------------------------------
let previewAudioCtx: AudioContext | null = null;
let activeSampleSource: AudioBufferSourceNode | null = null;

function ensureAudioCtx(): AudioContext {
  if (!previewAudioCtx) {
    previewAudioCtx = new AudioContext();
  }
  if (previewAudioCtx.state === "suspended") {
    void previewAudioCtx.resume();
  }
  return previewAudioCtx;
}

/** Min/max envelope of a sound, normalized to -1..1, ready to draw. */
export interface WavePeaks {
  min: Float32Array;
  max: Float32Array;
  duration: number;
}

const PEAK_BUCKETS = 256;

function computePeaks(buf: AudioBuffer, buckets = PEAK_BUCKETS): WavePeaks {
  const min = new Float32Array(buckets);
  const max = new Float32Array(buckets);
  const channels = Array.from({ length: buf.numberOfChannels }, (_, c) => buf.getChannelData(c));
  const len = buf.length;
  let absMax = 0;
  for (let b = 0; b < buckets; b++) {
    const from = Math.floor((b / buckets) * len);
    const to = Math.max(from + 1, Math.floor(((b + 1) / buckets) * len));
    let lo = 0;
    let hi = 0;
    for (const data of channels) {
      for (let i = from; i < to && i < len; i++) {
        const v = data[i];
        if (v < lo) lo = v;
        if (v > hi) hi = v;
      }
    }
    min[b] = lo;
    max[b] = hi;
    absMax = Math.max(absMax, -lo, hi);
  }
  if (absMax > 1e-4) {
    const k = 1 / absMax;
    for (let b = 0; b < buckets; b++) {
      min[b] *= k;
      max[b] *= k;
    }
  }
  return { min, max, duration: buf.duration };
}

// Decoded files are kept in a small LRU so audition after selection is instant.
const decodedCache = new Map<string, Promise<AudioBuffer>>();
const DECODED_CACHE_LIMIT = 24;

function decodeSampleFile(filePath: string): Promise<AudioBuffer> {
  const hit = decodedCache.get(filePath);
  if (hit) {
    decodedCache.delete(filePath);
    decodedCache.set(filePath, hit);
    return hit;
  }
  const job = (async () => {
    const b64 = await invoke<string>("read_audio_file_base64", { path: filePath });
    const binary = atob(b64);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) {
      bytes[i] = binary.charCodeAt(i);
    }
    return ensureAudioCtx().decodeAudioData(bytes.buffer);
  })();
  job.catch(() => decodedCache.delete(filePath));
  decodedCache.set(filePath, job);
  while (decodedCache.size > DECODED_CACHE_LIMIT) {
    const oldest = decodedCache.keys().next().value;
    if (oldest === undefined) break;
    decodedCache.delete(oldest);
  }
  return job;
}

// Peak extraction runs a few at a time so a big sample folder doesn't flood IPC.
const peakCache = new Map<string, Promise<WavePeaks>>();
const PEAK_CONCURRENCY = 3;
let peakJobsRunning = 0;
const peakQueue: (() => void)[] = [];

function schedulePeakJob<T>(job: () => Promise<T>): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const run = () => {
      peakJobsRunning++;
      job()
        .then(resolve, reject)
        .finally(() => {
          peakJobsRunning--;
          peakQueue.shift()?.();
        });
    };
    if (peakJobsRunning < PEAK_CONCURRENCY) run();
    else peakQueue.push(run);
  });
}

function cachedPeaks(key: string, make: () => Promise<WavePeaks>): Promise<WavePeaks> {
  const hit = peakCache.get(key);
  if (hit) return hit;
  const job = schedulePeakJob(make);
  job.catch(() => peakCache.delete(key));
  peakCache.set(key, job);
  return job;
}

/** Real waveform of an audio file on disk. */
export function getSamplePeaks(filePath: string): Promise<WavePeaks> {
  if (!isTauri) {
    // No filesystem in browser preview: show the synth stand-in we audition instead.
    return getSynthPeaks(filePath);
  }
  return cachedPeaks(`file:${filePath}`, async () => computePeaks(await decodeSampleFile(filePath)));
}

/** Waveform of a built-in preview sound, rendered offline through the same voice we audition. */
export function getSynthPeaks(kindOrName: string, midi = 60): Promise<WavePeaks> {
  return cachedPeaks(`synth:${kindOrName.toLowerCase()}:${midi}`, async () => {
    const sampleRate = 22050;
    const ctx = new OfflineAudioContext(1, Math.ceil(sampleRate * 0.4), sampleRate);
    const length = playSynthVoice(ctx, kindOrName, midi);
    const rendered = await ctx.startRendering();
    // Trim the silent tail so the shape fills the preview.
    const trimmed = new AudioBuffer({
      length: Math.min(rendered.length, Math.ceil(length * sampleRate)),
      numberOfChannels: 1,
      sampleRate,
    });
    trimmed.copyToChannel(rendered.getChannelData(0).subarray(0, trimmed.length), 0);
    return computePeaks(trimmed);
  });
}

export interface PreviewHandle {
  /** Seconds of audio that will play. */
  duration: number;
  /** AudioContext time the sound started at. */
  startedAt: number;
  context: AudioContext;
}

export async function auditionLocalSample(filePath: string): Promise<PreviewHandle> {
  if (!isTauri) {
    return auditionSynthPreview(filePath);
  }
  const decoded = await decodeSampleFile(filePath);
  const ctx = ensureAudioCtx();
  if (activeSampleSource) {
    try {
      activeSampleSource.stop();
    } catch {
      // ignore
    }
  }
  const src = ctx.createBufferSource();
  src.buffer = decoded;
  const gain = ctx.createGain();
  gain.gain.value = 0.85;
  src.connect(gain);
  gain.connect(ctx.destination);
  const startedAt = ctx.currentTime;
  src.start(startedAt);
  activeSampleSource = src;
  return { duration: decoded.duration, startedAt, context: ctx };
}

/**
 * Builds one preview voice on any audio context and returns its length in seconds.
 * Shared by live audition and offline waveform rendering so both match.
 */
interface VoiceOpts {
  /** Linear gain multiplier (channel volume × note velocity). */
  gain?: number;
  /** Held note length in seconds, for sustained voices. */
  length?: number;
}

let guitarClip: Float32Array<ArrayBuffer> | null = null;
/** Soft-clipping transfer curve shared by every guitar voice. */
function guitarCurve(): Float32Array<ArrayBuffer> {
  if (!guitarClip) {
    const n = 1024;
    const c = new Float32Array(n);
    for (let i = 0; i < n; i++) {
      const x = (i / (n - 1)) * 2 - 1;
      c[i] = Math.tanh(3.2 * x) / Math.tanh(3.2);
    }
    guitarClip = c;
  }
  return guitarClip;
}

const voiceBuses = new WeakMap<BaseAudioContext, AudioNode>();
/** One soft limiter per context so dense patterns don't clip. */
function voiceBus(ctx: BaseAudioContext): AudioNode {
  let bus = voiceBuses.get(ctx);
  if (!bus) {
    const comp = ctx.createDynamicsCompressor();
    comp.threshold.value = -14;
    comp.knee.value = 12;
    comp.ratio.value = 5;
    comp.attack.value = 0.004;
    comp.release.value = 0.15;
    comp.connect(ctx.destination);
    bus = comp;
    voiceBuses.set(ctx, bus);
  }
  return bus;
}

function noiseBurst(ctx: BaseAudioContext, dur: number, decay: number): AudioBufferSourceNode {
  const len = Math.max(1, Math.floor(ctx.sampleRate * dur));
  const buf = ctx.createBuffer(1, len, ctx.sampleRate);
  const data = buf.getChannelData(0);
  for (let i = 0; i < len; i++) data[i] = (Math.random() * 2 - 1) * Math.exp(-i / (len * decay));
  const src = ctx.createBufferSource();
  src.buffer = buf;
  return src;
}

function playSynthVoice(ctx: BaseAudioContext, kindOrName: string, midi: number, opts: VoiceOpts = {}): number {
  const now = ctx.currentTime;
  const lower = kindOrName.toLowerCase();
  const out = ctx.createGain();
  out.gain.value = opts.gain ?? 1;
  out.connect(voiceBus(ctx));
  const hold = Math.max(0.06, opts.length ?? 0.3);

  // Plain waveform instruments: a bare oscillator with a short attack and release.
  const wave = /^(sine|triangle|square|saw)/.exec(lower)?.[1];
  if (wave) {
    const osc = ctx.createOscillator();
    osc.type = wave === "saw" ? "sawtooth" : (wave as OscillatorType);
    osc.frequency.value = 440 * Math.pow(2, (midi - 69) / 12);
    const g = ctx.createGain();
    const end = now + hold;
    g.gain.setValueAtTime(0.0001, now);
    g.gain.linearRampToValueAtTime(0.22, now + 0.004);
    g.gain.setValueAtTime(0.22, end);
    g.gain.exponentialRampToValueAtTime(0.0001, end + 0.12);
    osc.connect(g).connect(out);
    osc.start(now);
    osc.stop(end + 0.14);
    return hold + 0.14;
  }

  if (lower.includes("kick")) {
    const osc = ctx.createOscillator();
    const g = ctx.createGain();
    osc.frequency.setValueAtTime(160, now);
    osc.frequency.exponentialRampToValueAtTime(46, now + 0.12);
    g.gain.setValueAtTime(0.65, now);
    g.gain.exponentialRampToValueAtTime(0.001, now + 0.28);
    osc.connect(g).connect(out);
    osc.start(now);
    osc.stop(now + 0.3);
    return 0.3;
  }

  if (lower.includes("crash")) {
    const dur = 1.2;
    const noise = noiseBurst(ctx, dur, 0.38);
    const hp = ctx.createBiquadFilter();
    hp.type = "highpass";
    hp.frequency.value = Math.min(5200, ctx.sampleRate * 0.45);
    const g = ctx.createGain();
    g.gain.value = 0.34;
    noise.connect(hp).connect(g).connect(out);
    noise.start(now);
    return dur;
  }

  if (lower.includes("tom")) {
    const f = 440 * Math.pow(2, (midi - 69) / 12);
    const osc = ctx.createOscillator();
    const g = ctx.createGain();
    osc.type = "sine";
    osc.frequency.setValueAtTime(f * 1.9, now);
    osc.frequency.exponentialRampToValueAtTime(f, now + 0.09);
    g.gain.setValueAtTime(0.7, now);
    g.gain.exponentialRampToValueAtTime(0.001, now + 0.34);
    osc.connect(g).connect(out);
    osc.start(now);
    osc.stop(now + 0.36);
    const click = noiseBurst(ctx, 0.02, 0.3);
    const cg = ctx.createGain();
    cg.gain.value = 0.18;
    click.connect(cg).connect(out);
    click.start(now);
    return 0.36;
  }

  if (lower.includes("rim") || lower.includes("perc")) {
    const click = ctx.createOscillator();
    const cg = ctx.createGain();
    click.type = "triangle";
    click.frequency.setValueAtTime(1700, now);
    click.frequency.exponentialRampToValueAtTime(900, now + 0.03);
    cg.gain.setValueAtTime(0.3, now);
    cg.gain.exponentialRampToValueAtTime(0.001, now + 0.05);
    click.connect(cg).connect(out);
    click.start(now);
    click.stop(now + 0.06);
    const noise = noiseBurst(ctx, 0.05, 0.3);
    const f = ctx.createBiquadFilter();
    f.type = "bandpass";
    f.frequency.value = 3200;
    const ng = ctx.createGain();
    ng.gain.value = 0.25;
    noise.connect(f).connect(ng).connect(out);
    noise.start(now);
    return 0.06;
  }

  if (lower.includes("hat") || lower.includes("clap") || lower.includes("snare")) {
    const isHat = lower.includes("hat");
    const open = lower.includes("open");
    const dur = isHat ? (open ? 0.3 : 0.08) : 0.18;
    const noise = noiseBurst(ctx, dur, open ? 0.45 : 0.28);
    const filter = ctx.createBiquadFilter();
    filter.type = isHat ? "highpass" : "bandpass";
    filter.frequency.value = Math.min(isHat ? 7200 : 1800, ctx.sampleRate * 0.45);
    const g = ctx.createGain();
    g.gain.value = isHat ? 0.32 : 0.45;
    noise.connect(filter).connect(g).connect(out);
    noise.start(now);
    if (lower.includes("snare")) {
      // a short tonal body under the noise
      const body = ctx.createOscillator();
      const bg = ctx.createGain();
      body.type = "triangle";
      body.frequency.setValueAtTime(220, now);
      body.frequency.exponentialRampToValueAtTime(150, now + 0.08);
      bg.gain.setValueAtTime(0.3, now);
      bg.gain.exponentialRampToValueAtTime(0.001, now + 0.1);
      body.connect(bg).connect(out);
      body.start(now);
      body.stop(now + 0.12);
    }
    return dur;
  }

  const freq = 440 * Math.pow(2, (midi - 69) / 12);
  const filter = ctx.createBiquadFilter();
  filter.type = "lowpass";
  const g = ctx.createGain();

  if (lower.includes("guitar") && !lower.includes("bass")) {
    // Distorted electric guitar: detuned saws -> tone filter -> tanh clipper -> cabinet roll-off.
    const isLead = lower.includes("lead");
    const muted = hold < 0.2; // short notes are palm-muted
    filter.frequency.value = muted ? 1000 : isLead ? 4200 : 3200;
    filter.Q.value = 0.7;
    const shaper = ctx.createWaveShaper();
    shaper.curve = guitarCurve();
    shaper.oversample = "2x";
    const drive = ctx.createGain();
    drive.gain.value = isLead ? 3.2 : 4.5;
    const cab = ctx.createBiquadFilter();
    cab.type = "lowpass";
    cab.frequency.value = 4800;
    const end = now + hold;
    const level = isLead ? 0.11 : 0.085;
    g.gain.setValueAtTime(0.0001, now);
    g.gain.linearRampToValueAtTime(level, now + 0.004);
    g.gain.setValueAtTime(level * (muted ? 0.8 : 1), Math.max(now + 0.006, end - 0.01));
    g.gain.exponentialRampToValueAtTime(0.0001, end + (muted ? 0.03 : 0.12));
    for (const det of [-7, 7]) {
      const osc = ctx.createOscillator();
      osc.type = "sawtooth";
      osc.frequency.value = freq;
      osc.detune.value = det;
      if (isLead && hold > 0.3) {
        // slow vibrato on held lead notes
        const lfo = ctx.createOscillator();
        const depth = ctx.createGain();
        lfo.frequency.value = 5.5;
        depth.gain.value = 14;
        lfo.connect(depth).connect(osc.detune);
        lfo.start(now + 0.12);
        lfo.stop(end + 0.2);
      }
      osc.connect(filter);
      osc.start(now);
      osc.stop(end + 0.2);
    }
    filter.connect(drive).connect(shaper).connect(cab).connect(g).connect(out);
    return hold + 0.15;
  }

  if (lower.includes("pad")) {
    // Slow, detuned saws for chords.
    filter.frequency.value = 1500;
    const end = now + hold;
    g.gain.setValueAtTime(0.0001, now);
    g.gain.linearRampToValueAtTime(0.09, now + Math.min(0.2, hold * 0.4));
    g.gain.setValueAtTime(0.09, end);
    g.gain.exponentialRampToValueAtTime(0.0001, end + 0.45);
    for (const det of [-7, 7]) {
      const osc = ctx.createOscillator();
      osc.type = "sawtooth";
      osc.frequency.value = freq;
      osc.detune.value = det;
      osc.connect(filter);
      osc.start(now);
      osc.stop(end + 0.5);
    }
    filter.connect(g).connect(out);
    return hold + 0.45;
  }

  if (lower.includes("pluck") || lower.includes("bell")) {
    filter.frequency.value = 5200;
    g.gain.setValueAtTime(0.0001, now);
    g.gain.linearRampToValueAtTime(0.32, now + 0.004);
    g.gain.exponentialRampToValueAtTime(0.001, now + 0.38);
    for (const [type, mul, lvl] of [["triangle", 1, 1], ["sine", 2, 0.35]] as const) {
      const osc = ctx.createOscillator();
      const og = ctx.createGain();
      osc.type = type;
      osc.frequency.value = freq * mul;
      og.gain.value = lvl;
      osc.connect(og).connect(filter);
      osc.start(now);
      osc.stop(now + 0.42);
    }
    filter.connect(g).connect(out);
    return 0.42;
  }

  const osc = ctx.createOscillator();
  osc.type = lower.includes("lead") ? "square" : "sawtooth";
  osc.frequency.setValueAtTime(freq, now);
  filter.frequency.setValueAtTime(lower.includes("lead") ? 3000 : 2400, now);
  filter.frequency.exponentialRampToValueAtTime(520, now + Math.min(0.25, hold));
  const level = lower.includes("lead") ? 0.14 : 0.25;
  g.gain.setValueAtTime(level, now);
  g.gain.setValueAtTime(level, now + Math.max(0.05, hold - 0.04));
  g.gain.exponentialRampToValueAtTime(0.001, now + Math.max(0.05, hold - 0.04) + 0.1);
  osc.connect(filter).connect(g).connect(out);
  osc.start(now);
  osc.stop(now + hold + 0.1);
  if (lower.includes("bass")) {
    const sub = ctx.createOscillator();
    const sg = ctx.createGain();
    sub.type = "sine";
    sub.frequency.value = freq;
    sg.gain.setValueAtTime(0.3, now);
    sg.gain.setValueAtTime(0.3, now + Math.max(0.05, hold - 0.04));
    sg.gain.exponentialRampToValueAtTime(0.001, now + Math.max(0.05, hold - 0.04) + 0.1);
    sub.connect(sg).connect(out);
    sub.start(now);
    sub.stop(now + hold + 0.1);
  }
  return hold + 0.1;
}

export function auditionSynthPreview(kindOrName: string, midi = 60, opts?: VoiceOpts): PreviewHandle {
  const ctx = ensureAudioCtx();
  const startedAt = ctx.currentTime;
  const duration = playSynthVoice(ctx, kindOrName, midi, opts);
  return { duration, startedAt, context: ctx };
}

// ---------------------------------------------------------------------------
// Browser-only mock backend (so `npm run dev` previews the full DAW in Chrome)
// ---------------------------------------------------------------------------
const MOCK_PLUGINS: PluginDescriptor[] = [
  {
    id: "org.depeche.kick",
    name: "Analog Kick",
    vendor: "Ghostnote",
    version: "0.1.0",
    category: "Instrument",
    format: "builtin",
    is_external: false,
    loadable: true,
    path: null,
    params: [
      { id: 0, name: "Pitch", unit: "Hz", min: 30, max: 110, default_value: 48 },
      { id: 1, name: "Sweep", unit: "Hz", min: 40, max: 400, default_value: 175 },
      { id: 2, name: "Decay", unit: "ms", min: 60, max: 800, default_value: 260 },
      { id: 3, name: "Drive", unit: "%", min: 0, max: 100, default_value: 28 },
    ],
  },
  {
    id: "org.depeche.snare",
    name: "Studio Snare",
    vendor: "Ghostnote",
    version: "0.1.0",
    category: "Instrument",
    format: "builtin",
    is_external: false,
    loadable: true,
    path: null,
    params: [
      { id: 0, name: "Tone", unit: "Hz", min: 110, max: 320, default_value: 185 },
      { id: 1, name: "Snappy", unit: "%", min: 0, max: 100, default_value: 75 },
      { id: 2, name: "Decay", unit: "ms", min: 50, max: 450, default_value: 165 },
      { id: 3, name: "Drive", unit: "%", min: 0, max: 100, default_value: 22 },
    ],
  },
  {
    id: "org.depeche.hihat",
    name: "Metal Hi-Hat",
    vendor: "Ghostnote",
    version: "0.1.0",
    category: "Instrument",
    format: "builtin",
    is_external: false,
    loadable: true,
    path: null,
    params: [
      { id: 0, name: "Decay", unit: "ms", min: 15, max: 450, default_value: 48 },
      { id: 1, name: "Brightness", unit: "%", min: 0, max: 100, default_value: 72 },
      { id: 2, name: "Metal", unit: "%", min: 0, max: 100, default_value: 48 },
    ],
  },
  {
    id: "org.depeche.clap",
    name: "Studio Clap",
    vendor: "Ghostnote",
    version: "0.1.0",
    category: "Instrument",
    format: "builtin",
    is_external: false,
    loadable: true,
    path: null,
    params: [
      { id: 0, name: "Decay", unit: "ms", min: 40, max: 450, default_value: 175 },
      { id: 1, name: "Spread", unit: "ms", min: 3, max: 35, default_value: 10 },
      { id: 2, name: "Tone", unit: "%", min: 0, max: 100, default_value: 58 },
    ],
  },
  {
    id: "org.depeche.tom",
    name: "Studio Tom",
    vendor: "Ghostnote",
    version: "0.1.0",
    category: "Instrument",
    format: "builtin",
    is_external: false,
    loadable: true,
    path: null,
    params: [
      { id: 0, name: "Pitch", unit: "Hz", min: 50, max: 320, default_value: 130 },
      { id: 1, name: "Bend", unit: "%", min: 0, max: 100, default_value: 35 },
      { id: 2, name: "Decay", unit: "ms", min: 80, max: 1500, default_value: 550 },
      { id: 3, name: "Attack", unit: "%", min: 0, max: 100, default_value: 35 },
    ],
  },
  {
    id: "org.depeche.cymbal",
    name: "Studio Cymbal",
    vendor: "Ghostnote",
    version: "0.1.0",
    category: "Instrument",
    format: "builtin",
    is_external: false,
    loadable: true,
    path: null,
    params: [
      { id: 0, name: "Decay", unit: "ms", min: 150, max: 6000, default_value: 2400 },
      { id: 1, name: "Tone", unit: "%", min: 0, max: 100, default_value: 60 },
      { id: 2, name: "Bell", unit: "%", min: 0, max: 100, default_value: 10 },
      { id: 3, name: "Wash", unit: "%", min: 0, max: 100, default_value: 80 },
    ],
  },
  {
    id: "org.depeche.percussion",
    name: "Percussion",
    vendor: "Ghostnote",
    version: "0.1.0",
    category: "Instrument",
    format: "builtin",
    is_external: false,
    loadable: true,
    path: null,
    params: [
      { id: 0, name: "Sound", unit: "Rimshot|Cowbell|Wood block|Shaker|Tambourine|Conga|Triangle", min: 0, max: 6, default_value: 1 },
      { id: 1, name: "Tune", unit: "st", min: -12, max: 12, default_value: 0 },
      { id: 2, name: "Length", unit: "%", min: 25, max: 300, default_value: 100 },
      { id: 3, name: "Tone", unit: "%", min: 0, max: 100, default_value: 50 },
    ],
  },
  {
    id: "org.depeche.sub-synth",
    name: "SubSynth",
    vendor: "Ghostnote",
    version: "0.1.0",
    category: "Instrument",
    format: "builtin",
    is_external: false,
    loadable: true,
    path: null,
    params: [
      { id: 0, name: "Wave", unit: "", min: 0, max: 3, default_value: 0 },
      { id: 1, name: "Cutoff", unit: "Hz", min: 80, max: 14000, default_value: 1100 },
      { id: 2, name: "Resonance", unit: "%", min: 0, max: 95, default_value: 34 },
      { id: 3, name: "Detune", unit: "ct", min: 0, max: 35, default_value: 6 },
      { id: 4, name: "Attack", unit: "ms", min: 1, max: 1000, default_value: 4 },
      { id: 5, name: "Decay", unit: "ms", min: 10, max: 1500, default_value: 190 },
      { id: 6, name: "Sustain", unit: "%", min: 0, max: 100, default_value: 45 },
      { id: 7, name: "Release", unit: "ms", min: 10, max: 2000, default_value: 110 },
    ],
  },
  {
    id: "org.depeche.wave-sine",
    name: "Sine",
    vendor: "Ghostnote",
    version: "0.1.0",
    category: "Instrument",
    format: "builtin",
    is_external: false,
    loadable: true,
    path: null,
    params: [
      { id: 0, name: "Attack", unit: "ms", min: 1, max: 500, default_value: 4 },
      { id: 1, name: "Release", unit: "ms", min: 10, max: 1500, default_value: 120 },
    ],
  },
  {
    id: "org.depeche.wave-triangle",
    name: "Triangle",
    vendor: "Ghostnote",
    version: "0.1.0",
    category: "Instrument",
    format: "builtin",
    is_external: false,
    loadable: true,
    path: null,
    params: [
      { id: 0, name: "Attack", unit: "ms", min: 1, max: 500, default_value: 4 },
      { id: 1, name: "Release", unit: "ms", min: 10, max: 1500, default_value: 120 },
    ],
  },
  {
    id: "org.depeche.wave-square",
    name: "Square",
    vendor: "Ghostnote",
    version: "0.1.0",
    category: "Instrument",
    format: "builtin",
    is_external: false,
    loadable: true,
    path: null,
    params: [
      { id: 0, name: "Attack", unit: "ms", min: 1, max: 500, default_value: 4 },
      { id: 1, name: "Release", unit: "ms", min: 10, max: 1500, default_value: 120 },
    ],
  },
  {
    id: "org.depeche.wave-saw",
    name: "Saw",
    vendor: "Ghostnote",
    version: "0.1.0",
    category: "Instrument",
    format: "builtin",
    is_external: false,
    loadable: true,
    path: null,
    params: [
      { id: 0, name: "Attack", unit: "ms", min: 1, max: 500, default_value: 4 },
      { id: 1, name: "Release", unit: "ms", min: 10, max: 1500, default_value: 120 },
    ],
  },
  {
    id: "org.depeche.example.fm-bell",
    name: "FM Bell",
    vendor: "Ghostnote Examples",
    version: "0.1.0",
    category: "Instrument",
    format: "dspf",
    is_external: true,
    loadable: true,
    path: "plugins/dspf_fm_bell.dll",
    params: [
      { id: 0, name: "Ratio", unit: "x", min: 0.5, max: 8.0, default_value: 2.0 },
      { id: 1, name: "FM Index", unit: "", min: 0, max: 12, default_value: 3.5 },
      { id: 2, name: "Decay", unit: "ms", min: 50, max: 2000, default_value: 650 },
      { id: 3, name: "Brightness", unit: "%", min: 0, max: 100, default_value: 60 },
    ],
  },
  {
    id: SAMPLER_ID,
    name: "Sampler",
    vendor: "Ghostnote",
    version: "0.1.0",
    category: "Instrument",
    format: "builtin",
    is_external: false,
    loadable: false,
    path: null,
    params: [
      { id: 0, name: "Gain", unit: "dB", min: -24, max: 12, default_value: 0 },
      { id: 1, name: "Root", unit: "note", min: 24, max: 96, default_value: 60 },
      { id: 2, name: "Attack", unit: "ms", min: 0, max: 200, default_value: 1 },
      { id: 3, name: "Release", unit: "ms", min: 5, max: 2000, default_value: 80 },
      { id: 4, name: "One-shot", unit: "", min: 0, max: 1, default_value: 1 },
      { id: 5, name: "Start", unit: "%", min: 0, max: 100, default_value: 0 },
      { id: 6, name: "End", unit: "%", min: 0, max: 100, default_value: 100 },
      { id: 7, name: "Reverse", unit: "Off|On", min: 0, max: 1, default_value: 0 },
      { id: 8, name: "Loop", unit: "Off|On", min: 0, max: 1, default_value: 0 },
      { id: 9, name: "Cutoff", unit: "Hz", min: 40, max: 20000, default_value: 20000 },
      { id: 10, name: "Resonance", unit: "%", min: 0, max: 100, default_value: 0 },
      { id: 11, name: "Fade in", unit: "ms", min: 0, max: 10000, default_value: 0 },
      { id: 12, name: "Fade out", unit: "ms", min: 0, max: 10000, default_value: 0 },
    ],
  },
  {
    id: DEPECHE_EQ_ID,
    name: "Ghostnote Equalizer",
    vendor: "Ghostnote",
    version: "1.0.0",
    category: "Effect",
    format: "builtin",
    is_external: false,
    loadable: true,
    path: null,
    params: [
      ...[45, 125, 320, 800, 2000, 5500, 12000].flatMap((f, i) => [
        { id: i * 5 + 0, name: `Band ${i + 1} Freq`, unit: "Hz", min: 20, max: 20000, default_value: f },
        { id: i * 5 + 1, name: `Band ${i + 1} Gain`, unit: "dB", min: -18, max: 18, default_value: 0 },
        { id: i * 5 + 2, name: `Band ${i + 1} Q`, unit: "", min: 0.2, max: 12, default_value: i === 0 || i === 6 ? 0.71 : 1.2 },
        { id: i * 5 + 3, name: `Band ${i + 1} Type`, unit: "", min: 0, max: 7, default_value: i === 0 ? 5 : i === 6 ? 7 : 6 },
        { id: i * 5 + 4, name: `Band ${i + 1} Order`, unit: "", min: 0, max: 3, default_value: 0 },
      ]),
      { id: 35, name: "Main Level", unit: "dB", min: -18, max: 18, default_value: 0 },
    ],
  },
  {
    id: SOFT_CLIP_ID,
    name: "Ghostnote Soft Clip",
    vendor: "Ghostnote",
    version: "1.0.0",
    category: "Effect",
    format: "builtin",
    is_external: false,
    loadable: true,
    path: null,
    params: [
      { id: 0, name: "Drive", unit: "dB", min: 0, max: 24, default_value: 6 },
      { id: 1, name: "Ceiling", unit: "dB", min: -12, max: 0, default_value: -1 },
      { id: 2, name: "Knee", unit: "%", min: 0, max: 100, default_value: 60 },
      { id: 3, name: "Output", unit: "dB", min: -12, max: 12, default_value: 0 },
      { id: 4, name: "Mix", unit: "%", min: 0, max: 100, default_value: 100 },
    ],
  },
  ...MOCK_VOCAL_FX,
];

/** Mirrors the default synths from `npm run fetch-plugins`. */
/** Folders added in the browser preview, which has no filesystem to search. */
const mockExtraFolders: string[] = [];
const mockPluginFolders = (): PluginFolder[] => [
  { path: "C:\\Program Files\\Common Files\\VST3", builtin: true, exists: true, found: 3 },
  ...mockExtraFolders.map((path) => ({ path, builtin: false, exists: true, found: 0 })),
];

const MOCK_DISCOVERED_VST: PluginDescriptor[] = [
  {
    id: "ext.vst3.dexed",
    name: "Dexed",
    vendor: "VST3",
    version: "detected",
    category: "VST Plugin",
    format: "vst3",
    is_external: true,
    loadable: true,
    path: "plugins/vst3/Dexed.vst3",
    params: [],
  },
  {
    id: "ext.vst3.jc303",
    name: "JC303",
    vendor: "VST3",
    version: "detected",
    category: "VST Plugin",
    format: "vst3",
    is_external: true,
    loadable: true,
    path: "plugins/vst3/JC303.vst3",
    params: [],
  },
  {
    id: "ext.vst3.moniquemonosynth",
    name: "Monique Monosynth",
    vendor: "VST3",
    version: "detected",
    category: "VST Plugin",
    format: "vst3",
    is_external: true,
    loadable: true,
    path: "plugins/vst3/MoniqueMonosynth.vst3",
    params: [],
  },
  {
    id: "ext.vst2.string-machine-vst",
    name: "String Machine",
    vendor: "VST2",
    version: "detected",
    category: "VST Plugin",
    format: "vst2",
    is_external: true,
    loadable: true,
    path: "plugins/vst2/string-machine-vst.dll",
    params: [],
  },
  {
    id: "ext.vst3.surge-xt",
    name: "Surge XT",
    vendor: "VST3",
    version: "detected",
    category: "VST Plugin",
    format: "vst3",
    is_external: true,
    loadable: true,
    path: "plugins/vst3/Surge XT.vst3",
    params: [],
  },
];

function makeSteps(
  activeIndices: number[],
  velMap?: Record<number, number>,
  length = 16
): { active: boolean; velocity: number; note: number }[] {
  return Array.from({ length }, (_, i) => ({
    active: activeIndices.includes(i),
    velocity: velMap?.[i] ?? 0.85,
    note: 60,
  }));
}

/** Mirrors the backend's Project::normalize: inserts exist, old channels get routed 1, 2, 3… */
function normalizeMockProject(p: Project): Project {
  if (!p.mixer || p.mixer.length === 0) {
    p.channels.forEach((c, i) => {
      if (c.mixer_track == null && i < MIXER_INSERTS) c.mixer_track = i + 1;
    });
  }
  p.arrangement = p.arrangement?.length ? p.arrangement : [
    { id: 1, track: 0, bar: 0, pattern: 0, length_bars: 2, muted: false },
    { id: 2, track: 0, bar: 2, pattern: 0, length_bars: 2, muted: false },
    { id: 3, track: 1, bar: 4, pattern: 1, length_bars: 2, muted: false },
  ];
  p.muted_tracks = p.muted_tracks ?? [];
  p.mixer = p.mixer ?? [];
  while (p.mixer.length < MIXER_INSERTS) p.mixer.push({ volume: 1, pan: 0, muted: false, solo: false });
  for (const c of p.channels) {
    if (c.mixer_track === undefined) c.mixer_track = null;
    if (c.mixer_track != null && (c.mixer_track < 1 || c.mixer_track > MIXER_INSERTS)) c.mixer_track = null;
  }
  return p;
}

function freeMixerTrack(p: Project): number | null {
  return freeTrack(p.channels, p.mixer);
}

/** Changes the demo project's connections, or refuses like the engine does. */
function mockConnect(from: number, to: number) {
  if (!canConnect(mockProject.mixer, from, to)) {
    throw new Error(`Mixer track ${from} can't go to track ${to}: the signal would go round in a circle`);
  }
}

function makeStarterMockProject(): Project {
  const demo = buildDemoSong();
  return normalizeMockProject({
    name: "Midnight Ghost",
    bpm: 124,
    swing: 0,
    master_volume: 0.85,
    metronome: false,
    active_pattern: 0,
    next_channel_id: 11,
    next_note_id: demo.nextNoteId,
    mixer: [],
    arrangement: demo.arrangement,
    muted_tracks: [],
    automation: [],
    channels: [
      {
        id: 1,
        name: "Kick",
        plugin_id: "org.depeche.kick",
        color: [198, 93, 71],
        volume: 0.95,
        pan: 0,
        muted: false,
        solo: false,
        mixer_track: null,
        param_values: [[0, 48], [1, 175], [2, 260], [3, 28]],
      },
      {
        id: 2,
        name: "Snare",
        plugin_id: "org.depeche.snare",
        color: [204, 152, 68],
        volume: 0.82,
        pan: 0,
        muted: false,
        solo: false,
        mixer_track: null,
        param_values: [[0, 185], [1, 75], [2, 165], [3, 22]],
      },
      {
        id: 3,
        name: "Closed Hat",
        plugin_id: "org.depeche.hihat",
        color: [122, 162, 142],
        volume: 0.72,
        pan: -0.18,
        muted: false,
        solo: false,
        mixer_track: null,
        param_values: [[0, 48], [1, 72], [2, 48]],
      },
      {
        id: 4,
        name: "Clap",
        plugin_id: "org.depeche.clap",
        color: [176, 126, 152],
        volume: 0.72,
        pan: 0.16,
        muted: false,
        solo: false,
        mixer_track: null,
        param_values: [[0, 175], [1, 10], [2, 58]],
      },
      {
        id: 5,
        name: "Bass Synth",
        plugin_id: "org.depeche.sub-synth",
        color: [98, 144, 186],
        volume: 0.78,
        pan: 0,
        muted: false,
        solo: false,
        mixer_track: null,
        param_values: [
          [0, 0], [1, 1100], [2, 34], [3, 6],
          [4, 4], [5, 190], [6, 45], [7, 110],
        ],
      },
      {
        id: 6,
        name: "Lead Synth",
        plugin_id: "org.depeche.sub-synth",
        color: [145, 168, 92],
        volume: 0.65,
        pan: 0.12,
        muted: false,
        solo: false,
        mixer_track: null,
        param_values: [
          [0, 1], [1, 3600], [2, 18], [3, 10],
          [4, 12], [5, 240], [6, 55], [7, 260],
        ],
      },
      {
        id: 7,
        name: "Open Hat",
        plugin_id: "org.depeche.hihat",
        color: [150, 180, 160],
        volume: 0.6,
        pan: 0.22,
        muted: false,
        solo: false,
        mixer_track: null,
        param_values: [[0, 230], [1, 66], [2, 55]],
      },
      {
        id: 8,
        name: "Rim",
        plugin_id: "org.depeche.snare",
        color: [190, 140, 120],
        volume: 0.55,
        pan: -0.25,
        muted: false,
        solo: false,
        mixer_track: null,
        param_values: [[0, 300], [1, 20], [2, 60], [3, 10]],
      },
      {
        id: 9,
        name: "Pad",
        plugin_id: "org.depeche.sub-synth",
        color: [140, 120, 200],
        volume: 0.6,
        pan: 0,
        muted: false,
        solo: false,
        mixer_track: null,
        param_values: [
          [0, 1], [1, 1400], [2, 12], [3, 14],
          [4, 380], [5, 600], [6, 80], [7, 900],
        ],
      },
      {
        id: 10,
        name: "Pluck",
        plugin_id: "org.depeche.sub-synth",
        color: [98, 168, 176],
        volume: 0.55,
        pan: -0.1,
        muted: false,
        solo: false,
        mixer_track: null,
        param_values: [
          [0, 2], [1, 4200], [2, 22], [3, 5],
          [4, 2], [5, 150], [6, 10], [7, 140],
        ],
      },
    ],
    patterns: demo.patterns,
  });
}

/**
 * The browser demo song: "Midnight Ghost", A-minor melodic house at 124 BPM (Am - F - C - G).
 * Patterns are split by role (drums, bass, chords, arp, lead) so the playlist can layer them
 * on separate tracks like a real arrangement: intro, verse, build, drop, breakdown, drop, outro.
 */
const DEMO_PATTERN = {
  mainLoop: 0,
  drums: 1,
  drumsLite: 2,
  drumsBuild: 3,
  drumsDrop: 4,
  bass: 5,
  chords: 6,
  arp: 7,
  lead: 8,
} as const;

function buildDemoSong(): { patterns: Pattern[]; arrangement: ArrangementClip[]; nextNoteId: number } {
  let nid = 1;
  type NoteSpec = [pitch: number, start: number, dur: number, vel: number];
  const notes = (specs: NoteSpec[]) =>
    specs.map(([pitch, start_step, duration_steps, velocity]) => ({
      id: nid++,
      pitch,
      start_step,
      duration_steps,
      velocity,
    }));
  const track = (channel_id: number, steps: ReturnType<typeof makeSteps>, n: NoteSpec[] = []) => ({
    channel_id,
    steps,
    notes: notes(n),
  });
  const none = (len = 16) => makeSteps([], undefined, len);
  const all16 = Array.from({ length: 16 }, (_, i) => i);
  const sixteenths = Object.fromEntries(all16.map((i) => [i, i % 4 === 0 ? 0.8 : i % 2 ? 0.38 : 0.62]));
  const offbeats = [2, 6, 10, 14];

  // Chord progression, 8 steps each: Am, F, C, G. Roots for the bass line.
  const chords = [
    [57, 60, 64],
    [53, 57, 60],
    [55, 60, 64],
    [55, 59, 62],
  ];
  const roots = [45, 41, 48, 43];

  const padNotes: NoteSpec[] = chords.flatMap((c, i) => c.map((p) => [p, i * 8, 8, 0.55] as NoteSpec));
  const bassNotes: NoteSpec[] = roots.flatMap((r, i): NoteSpec[] => [
    [r, i * 8, 1.5, 0.92],
    [r, i * 8 + 2, 0.75, 0.7],
    [r + 12, i * 8 + 3, 0.5, 0.62],
    [r, i * 8 + 6, 1.0, 0.82],
  ]);
  const arpVel = [0.78, 0.6, 0.7, 0.6];
  const arpNotes: NoteSpec[] = chords.flatMap((c, i): NoteSpec[] =>
    [c[0], c[1], c[2], c[1]].map((p, k) => [p + 12, i * 8 + k * 2, 1, arpVel[k]] as NoteSpec)
  );
  const leadNotes: NoteSpec[] = [
    [76, 0, 2, 0.82], [72, 3, 1, 0.7], [74, 5, 1.5, 0.76], // Am
    [72, 8, 2, 0.8], [69, 11, 1, 0.7], [72, 13, 1.5, 0.76], // F
    [76, 16, 2, 0.86], [79, 19, 1, 0.76], [76, 21, 1, 0.7], [74, 23, 1, 0.7], // C
    [74, 24, 2, 0.8], [71, 27, 1.5, 0.7], [67, 29, 3, 0.82], // G
  ];

  // Drum parts (one bar) as reusable track lists.
  const drumsVerse = () => [
    track(1, makeSteps([0, 4, 8, 12])),
    track(2, makeSteps([4, 12])),
    track(3, makeSteps([0, 2, 4, 6, 8, 10, 12, 14, 15], { 0: 0.55, 2: 0.95, 4: 0.55, 6: 0.95, 8: 0.55, 10: 0.95, 12: 0.55, 14: 0.95, 15: 0.5 })),
    track(4, makeSteps([12])),
    track(7, makeSteps([6, 14], { 6: 0.75, 14: 0.85 })),
    track(8, makeSteps([3, 11], { 3: 0.55, 11: 0.45 })),
  ];
  const drumsLite = () => [
    track(1, makeSteps([0, 4, 8, 12], { 0: 0.8, 4: 0.8, 8: 0.8, 12: 0.8 })),
    track(3, makeSteps(offbeats, { 2: 0.6, 6: 0.6, 10: 0.6, 14: 0.7 })),
    track(7, makeSteps([14], { 14: 0.7 })),
  ];
  const drumsBuild = () => [
    track(1, makeSteps([0, 4, 8, 12])),
    track(2, makeSteps([8, 10, 12, 13, 14, 15], { 8: 0.4, 10: 0.5, 12: 0.65, 13: 0.75, 14: 0.9, 15: 1 })),
    track(3, makeSteps(all16, sixteenths)),
    track(4, makeSteps([15], { 15: 0.9 })),
  ];
  const drumsDrop = () => [
    track(1, makeSteps([0, 4, 8, 12])),
    track(2, makeSteps([4, 12])),
    track(3, makeSteps(all16, sixteenths)),
    track(4, makeSteps([4, 12], { 4: 0.85, 12: 0.95 })),
    track(7, makeSteps(offbeats, { 2: 0.7, 6: 0.8, 10: 0.7, 14: 0.9 })),
    track(8, makeSteps([3, 7, 11, 15], { 3: 0.55, 7: 0.4, 11: 0.5, 15: 0.4 })),
  ];

  // Pattern 1: everything at once (one bar, Am to F), so Play sounds great right away in
  // pattern mode. The full Am - F - C - G progression plays in the arrangement.
  const bar1 = (specs: NoteSpec[]) => specs.filter(([, start]) => start < 16);
  const mainLoop: Pattern = {
    name: "Main Loop",
    num_steps: 16,
    tracks: [
      track(1, makeSteps([0, 4, 8, 12])),
      track(2, makeSteps([4, 12])),
      track(3, makeSteps(all16, sixteenths)),
      track(4, makeSteps([4, 12], { 4: 0.85, 12: 0.95 })),
      track(5, none(), bar1(bassNotes)),
      track(6, none(), bar1(leadNotes)),
      track(7, makeSteps(offbeats, { 2: 0.7, 6: 0.8, 10: 0.7, 14: 0.9 })),
      track(8, makeSteps([3, 7, 11, 15], { 3: 0.55, 7: 0.4, 11: 0.5, 15: 0.4 })),
      track(9, none(), bar1(padNotes)),
      track(10, none(), bar1(arpNotes)),
    ],
  };
  const patterns: Pattern[] = [
    mainLoop,
    { name: "Drums", num_steps: 16, tracks: drumsVerse() },
    { name: "Drums Lite", num_steps: 16, tracks: drumsLite() },
    { name: "Drums Build", num_steps: 16, tracks: drumsBuild() },
    { name: "Drums Drop", num_steps: 16, tracks: drumsDrop() },
    { name: "Bass", num_steps: 32, tracks: [track(5, none(32), bassNotes)] },
    { name: "Chords", num_steps: 32, tracks: [track(9, none(32), padNotes)] },
    { name: "Arp", num_steps: 32, tracks: [track(10, none(32), arpNotes)] },
    { name: "Lead", num_steps: 32, tracks: [track(6, none(32), leadNotes)] },
  ];

  // Arrangement, 36 bars: one playlist track per role so the parts layer.
  const P = DEMO_PATTERN;
  let cid = 1;
  const clip = (track: number, bar: number, pattern: number, length_bars: number): ArrangementClip => ({
    id: cid++,
    track,
    bar,
    pattern,
    length_bars,
    muted: false,
  });
  const arrangement: ArrangementClip[] = [
    // Track 1, drums: intro, verse, build, drop, breakdown (none), riser, drop 2, outro
    clip(0, 0, P.drumsLite, 4),
    clip(0, 4, P.drums, 7),
    clip(0, 11, P.drumsBuild, 1),
    clip(0, 12, P.drumsDrop, 8),
    clip(0, 23, P.drumsBuild, 1),
    clip(0, 24, P.drumsDrop, 8),
    clip(0, 32, P.drumsLite, 4),
    // Track 2, bass: out for the first four bars and the breakdown
    clip(1, 4, P.bass, 16),
    clip(1, 22, P.bass, 10),
    // Track 3, chords: the whole song
    clip(2, 0, P.chords, 36),
    // Track 4, arp: teases in at bar 2, then rides along
    clip(3, 2, P.arp, 2),
    clip(3, 8, P.arp, 28),
    // Track 5, lead: the hook, on both drops
    clip(4, 12, P.lead, 8),
    clip(4, 24, P.lead, 8),
  ];
  return { patterns, arrangement, nextNoteId: nid };
}


// ---------------------------------------------------------------------------
// Demo song 2: "Haunted Highway", E-minor/G-major rock at 140 BPM.
// Two rhythm guitars (double-tracked), bass, lead guitar and a full kit with crash and toms.
// ---------------------------------------------------------------------------
function buildRockSong(): { patterns: Pattern[]; arrangement: ArrangementClip[]; nextNoteId: number } {
  let nid = 1;
  type NoteSpec = [pitch: number, start: number, dur: number, vel: number];
  const notes = (specs: NoteSpec[]) =>
    specs.map(([pitch, start_step, duration_steps, velocity]) => ({
      id: nid++,
      pitch,
      start_step,
      duration_steps,
      velocity,
    }));
  const track = (channel_id: number, steps: ReturnType<typeof makeSteps>, n: NoteSpec[] = []) => ({
    channel_id,
    steps,
    notes: notes(n),
  });
  const none = (len = 16) => makeSteps([], undefined, len);
  const steps32 = (idx: number[], vel?: Record<number, number>) => makeSteps(idx, vel, 32);
  const evens = (from: number, to: number) => {
    const out: number[] = [];
    for (let i = from; i <= to; i += 2) out.push(i);
    return out;
  };
  const accents = (idx: number[], strong: number, soft: number) =>
    Object.fromEntries(idx.map((i) => [i, i % 4 === 0 ? strong : soft]));

  // Power chords (root, fifth, octave) and bass roots.
  const Em = [52, 59, 64];
  const C = [48, 55, 60];
  const G = [55, 62, 67];
  const D = [50, 57, 62];
  const root = { Em: 40, C: 36, G: 43, D: 38 };

  // Palm-muted syncopated chug (one bar) and open strum (one bar) for a chord.
  const chugSteps = [0, 2, 3, 6, 8, 10, 11, 14];
  const chug = (chord: number[], off: number): NoteSpec[] =>
    chugSteps.flatMap((st) =>
      chord.map((p) => [p, off + st, 0.6, st % 8 === 0 ? 0.95 : st % 8 === 3 ? 0.6 : 0.74] as NoteSpec)
    );
  const strumHits: [number, number, number][] = [
    [0, 3.5, 0.92], [4, 1.5, 0.7], [6, 1.5, 0.7], [8, 3.5, 0.92], [12, 1.5, 0.7], [14, 1.7, 0.76],
  ];
  const strum = (chord: number[], off: number): NoteSpec[] =>
    strumHits.flatMap(([st, dur, vel]) => chord.map((p) => [p, off + st, dur, vel] as NoteSpec));
  const bassLine = (r: number, off: number): NoteSpec[] => [
    ...evens(0, 14).map((st) => [r, off + st, 1.4, st % 8 === 0 ? 0.96 : 0.82] as NoteSpec),
    [r + 12, off + 11, 0.5, 0.58],
  ];

  const chugA = [...chug(Em, 0), ...chug(C, 16)];
  const strumA = [...strum(Em, 0), ...strum(C, 16)];
  const strumB = [...strum(G, 0), ...strum(D, 16)];
  const bassA = [...bassLine(root.Em, 0), ...bassLine(root.C, 16)];
  const bassB = [...bassLine(root.G, 0), ...bassLine(root.D, 16)];

  const hook1: NoteSpec[] = [
    [74, 0, 2, 0.85], [71, 2, 1.5, 0.75], [74, 4, 2, 0.85], [79, 8, 4, 0.92],
    [78, 16, 2, 0.85], [74, 18, 1.5, 0.75], [78, 20, 2, 0.85], [81, 24, 6, 0.92],
  ];
  const hook2: NoteSpec[] = [
    [76, 0, 2, 0.85], [71, 2, 1.5, 0.75], [76, 4, 2, 0.85], [79, 8, 2, 0.9], [76, 10, 2, 0.8],
    [72, 16, 2, 0.85], [76, 18, 1.5, 0.75], [79, 20, 2, 0.85], [76, 24, 6, 0.92],
  ];
  const solo1: NoteSpec[] = [
    [76, 0, 1, 0.8], [79, 1, 1, 0.8], [81, 2, 2, 0.9], [79, 4, 1, 0.8], [76, 5, 1, 0.8], [74, 6, 2, 0.85], [76, 8, 5, 0.95],
    [72, 16, 1, 0.8], [76, 17, 1, 0.8], [79, 18, 2, 0.9], [76, 20, 1, 0.8], [72, 21, 1, 0.8], [71, 22, 2, 0.85], [72, 24, 6, 0.95],
  ];
  const solo2: NoteSpec[] = [
    [83, 0, 2, 0.9], [81, 2, 1, 0.8], [79, 3, 1, 0.8], [76, 4, 2, 0.85], [79, 6, 2, 0.85], [81, 8, 6, 0.95],
    [79, 16, 2, 0.9], [76, 18, 1, 0.8], [74, 19, 1, 0.8], [72, 20, 2, 0.85], [76, 22, 2, 0.85], [79, 24, 7, 0.95],
  ];
  const fillToms: NoteSpec[] = [
    [50, 26, 1, 0.85], [50, 27, 1, 0.8], [47, 28, 1, 0.9], [47, 29, 1, 0.85], [43, 30, 1, 0.95], [43, 31, 1, 0.95],
  ];

  // Drum kit: 1 kick, 2 snare, 3 hi-hat, 4 crash, 5 toms. Two-bar patterns.
  const hats = evens(0, 30);
  const drumsVerse = () => [
    track(1, steps32([0, 8, 10, 16, 24, 26])),
    track(2, steps32([4, 12, 20, 28], { 4: 0.9, 12: 0.9, 20: 0.9, 28: 0.95 })),
    track(3, steps32(hats, accents(hats, 0.85, 0.55))),
  ];
  const drumsChorus = () => [
    track(1, steps32([0, 2, 8, 10, 16, 18, 24, 26])),
    track(2, steps32([4, 12, 20, 28], { 4: 1, 12: 1, 20: 1, 28: 1 })),
    track(3, steps32(hats, accents(hats, 0.95, 0.7))),
    track(4, steps32([0, 16], { 0: 0.9, 16: 0.6 })),
  ];
  const drumsFill = () => [
    track(1, steps32([0, 8, 10, 16, 30])),
    track(2, steps32([4, 12, 20, 22, 24, 25], { 4: 0.9, 12: 0.9, 20: 0.85, 22: 0.9, 24: 0.95, 25: 1 })),
    track(3, steps32(evens(0, 14), accents(evens(0, 14), 0.85, 0.55))),
    track(5, none(32), fillToms),
  ];
  const drumsHalf = () => [
    track(1, steps32([0, 16])),
    track(2, steps32([8, 24], { 8: 0.9, 24: 0.9 })),
    track(3, steps32([0, 4, 8, 12, 16, 20, 24, 28], { 0: 0.7, 4: 0.5, 8: 0.7, 12: 0.5, 16: 0.7, 20: 0.5, 24: 0.7, 28: 0.5 })),
  ];

  // Pattern 1: one bar of everything, for instant pattern-mode playback.
  const bar1 = (specs: NoteSpec[]) => specs.filter(([, start]) => start < 16);
  const mainLoop: Pattern = {
    name: "Main Loop",
    num_steps: 16,
    tracks: [
      track(1, makeSteps([0, 8, 10])),
      track(2, makeSteps([4, 12], { 4: 0.95, 12: 0.95 })),
      track(3, makeSteps(evens(0, 14), accents(evens(0, 14), 0.9, 0.6))),
      track(4, makeSteps([0], { 0: 0.8 })),
      track(6, none(), bar1(chug(Em, 0))),
      track(7, none(), bar1(chug(Em, 0))),
      track(8, none(), bar1(bassLine(root.Em, 0))),
      track(9, none(), bar1(hook2)),
    ],
  };

  const patterns: Pattern[] = [
    mainLoop,
    { name: "Drums Verse", num_steps: 32, tracks: drumsVerse() },
    { name: "Drums Chorus", num_steps: 32, tracks: drumsChorus() },
    { name: "Drums Fill", num_steps: 32, tracks: drumsFill() },
    { name: "Drums Half", num_steps: 32, tracks: drumsHalf() },
    { name: "Chug Em-C", num_steps: 32, tracks: [track(6, none(32), chugA), track(7, none(32), chugA)] },
    { name: "Strum Em-C", num_steps: 32, tracks: [track(6, none(32), strumA), track(7, none(32), strumA)] },
    { name: "Strum G-D", num_steps: 32, tracks: [track(6, none(32), strumB), track(7, none(32), strumB)] },
    { name: "Bass Em-C", num_steps: 32, tracks: [track(8, none(32), bassA)] },
    { name: "Bass G-D", num_steps: 32, tracks: [track(8, none(32), bassB)] },
    { name: "Hook G-D", num_steps: 32, tracks: [track(9, none(32), hook1)] },
    { name: "Hook Em-C", num_steps: 32, tracks: [track(9, none(32), hook2)] },
    { name: "Solo 1", num_steps: 32, tracks: [track(9, none(32), solo1)] },
    { name: "Solo 2", num_steps: 32, tracks: [track(9, none(32), solo2)] },
  ];
  const [, DV, DC, DF, DH, CH, SA, SB, BA, BB, H1, H2, S1, S2] = patterns.map((_, i) => i);

  // Arrangement, 44 bars. Tracks: 0 drums, 1 bass, 2 rhythm guitars, 3 lead.
  let cid = 1;
  const clip = (t: number, bar: number, pattern: number, len: number): ArrangementClip => ({
    id: cid++,
    track: t,
    bar,
    pattern,
    length_bars: len,
    muted: false,
  });
  const chorus = (at: number, lead: boolean): ArrangementClip[] => [
    clip(1, at, BB, 2), clip(1, at + 2, BA, 2), clip(1, at + 4, BB, 2), clip(1, at + 6, BA, 2),
    clip(2, at, SB, 2), clip(2, at + 2, SA, 2), clip(2, at + 4, SB, 2), clip(2, at + 6, SA, 2),
    ...(lead
      ? [clip(3, at, H1, 2), clip(3, at + 2, H2, 2), clip(3, at + 4, H1, 2), clip(3, at + 6, H2, 2)]
      : [clip(3, at + 4, H1, 2), clip(3, at + 6, H2, 2)]),
  ];
  const arrangement: ArrangementClip[] = [
    // Intro: lone riff, drums in at bar 3
    clip(2, 0, CH, 4),
    clip(0, 2, DH, 2),
    // Verse 1
    clip(0, 4, DV, 6), clip(0, 10, DF, 2), clip(1, 4, BA, 8), clip(2, 4, CH, 8),
    // Chorus 1 (lead joins for the second half)
    clip(0, 12, DC, 8), ...chorus(12, false),
    // Verse 2
    clip(0, 20, DV, 6), clip(0, 26, DF, 2), clip(1, 20, BA, 8), clip(2, 20, CH, 8),
    // Solo
    clip(0, 28, DC, 8), clip(1, 28, BA, 8), clip(2, 28, SA, 8),
    clip(3, 28, S1, 2), clip(3, 30, S2, 2), clip(3, 32, S1, 2), clip(3, 34, S2, 2),
    // Final chorus and a closing fill
    clip(0, 36, DC, 6), clip(0, 42, DF, 2), ...chorus(36, true),
  ];
  return { patterns, arrangement, nextNoteId: nid };
}

function makeRockMockProject(): Project {
  const song = buildRockSong();
  const sub = (
    id: number,
    name: string,
    color: [number, number, number],
    volume: number,
    pan: number,
    params: [number, number][]
  ) => ({
    id,
    name,
    plugin_id: "org.depeche.sub-synth",
    color,
    volume,
    pan,
    muted: false,
    solo: false,
    mixer_track: null,
    param_values: params,
  });
  const drum = (
    id: number,
    name: string,
    plugin_id: string,
    color: [number, number, number],
    volume: number,
    pan: number,
    params: [number, number][]
  ) => ({ id, name, plugin_id, color, volume, pan, muted: false, solo: false, mixer_track: null, param_values: params });
  return normalizeMockProject({
    name: "Haunted Highway",
    bpm: 140,
    swing: 0,
    master_volume: 0.85,
    metronome: false,
    active_pattern: 0,
    next_channel_id: 10,
    next_note_id: song.nextNoteId,
    mixer: [],
    arrangement: song.arrangement,
    muted_tracks: [],
    automation: [],
    channels: [
      drum(1, "Kick", "org.depeche.kick", [198, 93, 71], 0.95, 0, [[0, 52], [1, 150], [2, 300], [3, 35]]),
      drum(2, "Snare", "org.depeche.snare", [204, 152, 68], 0.9, 0, [[0, 200], [1, 85], [2, 190], [3, 40]]),
      drum(3, "Hi-Hat", "org.depeche.hihat", [122, 162, 142], 0.6, -0.2, [[0, 60], [1, 60], [2, 40]]),
      drum(4, "Crash", "org.depeche.hihat", [180, 170, 120], 0.55, 0.3, [[0, 450], [1, 80], [2, 70]]),
      drum(5, "Toms", "org.depeche.kick", [176, 126, 110], 0.8, 0.1, [[0, 90], [1, 200], [2, 380], [3, 10]]),
      sub(6, "Rhythm Gtr L", [188, 96, 96], 0.7, -0.55, [[0, 0], [1, 3800], [2, 20], [3, 12], [4, 2], [5, 250], [6, 80], [7, 120]]),
      sub(7, "Rhythm Gtr R", [188, 120, 96], 0.7, 0.55, [[0, 0], [1, 3800], [2, 20], [3, 12], [4, 2], [5, 250], [6, 80], [7, 120]]),
      sub(8, "Bass Guitar", [98, 144, 186], 0.85, 0, [[0, 0], [1, 900], [2, 18], [3, 4], [4, 3], [5, 200], [6, 70], [7, 80]]),
      sub(9, "Lead Guitar", [145, 168, 92], 0.6, 0.15, [[0, 1], [1, 4800], [2, 25], [3, 8], [4, 6], [5, 300], [6, 85], [7, 180]]),
    ],
    patterns: song.patterns,
  });
}

/** Songs the browser demo can switch between (File > Demo songs). */
export const DEMO_SONGS = [
  { id: "rock", title: "Haunted Highway", meta: "rock · 140 BPM" },
  { id: "midnight", title: "Midnight Ghost", meta: "melodic house · 124 BPM" },
] as const;
export type DemoSongId = (typeof DEMO_SONGS)[number]["id"];

/** `?song=rock|midnight` in the page URL lets the website deep-link to a demo song. */
function songFromUrl(): DemoSongId | undefined {
  try {
    const q = new URLSearchParams(window.location.search).get("song");
    return DEMO_SONGS.find((s) => s.id === q)?.id;
  } catch {
    return undefined;
  }
}

/** The demo opens on the rock song; VITE_DEMO_SONG=midnight starts on the house track instead. */
function makeDemoProject(id?: DemoSongId): Project {
  const which = id ?? songFromUrl() ?? (import.meta.env.VITE_DEMO_SONG === "midnight" ? "midnight" : "rock");
  return which === "rock" ? makeRockMockProject() : makeStarterMockProject();
}

let mockProject = makeDemoProject();
let midiTarget = 0;
/** A key of a MIDI keyboard went down or up; `step` is the one heard in the pattern then. */
export interface MidiActivity {
  note: number;
  velocity: number;
  on: boolean;
  channel_id: number;
  step: number;
}

const midiListeners = new Set<(e: MidiActivity) => void>();

/** A knob, fader or wheel of a controller moved; numbered as in `MidiControl`. */
export interface MidiMove {
  controller: number;
  channel: number;
  /** 0..1 */
  value: number;
}
const midiMoveListeners = new Set<(e: MidiMove) => void>();

type MidiAccessLike = { inputs: Map<string, { name?: string | null; onmidimessage: ((ev: { data?: Uint8Array | null }) => void) | null }> };
let webMidi: Promise<MidiAccessLike | null> | null = null;
/** Web MIDI, asked for once; null where the browser has none or the user said no. */
function webMidiAccess(): Promise<MidiAccessLike | null> {
  const nav = navigator as unknown as { requestMIDIAccess?: () => Promise<MidiAccessLike> };
  if (!nav.requestMIDIAccess) return Promise.resolve(null);
  webMidi ??= nav.requestMIDIAccess().catch(() => null);
  return webMidi;
}

/** One raw MIDI message: a note on or off, or a knob or wheel. Note-on with velocity 0 is a note-off. */
export function parseMidiMessage(bytes: number[]): { kind: "on"; note: number; velocity: number } | { kind: "off"; note: number } | ({ kind: "move" } & MidiMove) | null {
  if (bytes.length < 3) return null;
  const [status, a, b] = bytes;
  const type = status & 0xf0;
  if (type === 0x90 && b > 0) return { kind: "on", note: a & 0x7f, velocity: b & 0x7f };
  if (type === 0x90 || type === 0x80) return { kind: "off", note: a & 0x7f };
  // Sustain, and "all notes off" and the like, aren't knobs.
  if (type === 0xb0 && a !== 64 && a < 120) return { kind: "move", controller: a, channel: status & 0x0f, value: (b & 0x7f) / 127 };
  if (type === 0xe0) return { kind: "move", controller: 129, channel: status & 0x0f, value: Math.min(1, (a + b * 128) / 16383) };
  return null;
}

const LUFS_FLOOR = -120;
/** The demo has no real signal: it derives plausible loudness from the animated level. */
const mockLoud = { momentary: LUFS_FLOOR, shortTerm: LUFS_FLOOR, integrated: LUFS_FLOOR, energy: 0, blocks: 0 };

let mockPlaying = false;
let mockSongMode = false;
let mockSongLoop: [number, number] | null = null;
/** Song length in steps: the end of the last audible clip. */
function mockSongLength(): number {
  return mockProject.arrangement
    .filter((c) => !c.muted && !mockProject.muted_tracks.includes(c.track))
    .reduce((m, c) => Math.max(m, (c.bar + c.length_bars) * 16), 0);
}
let mockPlayhead = 0;
let mockMinLoop = 0;
let mockLastStep = -1;

// ---------------------------------------------------------------------------
// Unified DAW Bridge API
// ---------------------------------------------------------------------------
const NEEDS_DESKTOP = "Recording needs the desktop app";

export const dawBridge = {
  async getInitialState(): Promise<InitialState> {
    if (isTauri) {
      return invoke<InitialState>("get_initial_state");
    }
    return {
      project: structuredClone(mockProject),
      plugins: MOCK_PLUGINS,
      discovered_vst: MOCK_DISCOVERED_VST,
      device_name: MOCK_DEVICE,
      sample_rate: 48000,
      plugins_dir: "plugins/",
      sample_trees: [
        {
          name: "Factory Packs (Preview)",
          path: "/factory",
          kind: "folder",
          extension: null,
          children: [
            {
              name: "Drums",
              path: "/factory/drums",
              kind: "folder",
              extension: null,
              children: [
                { name: "808_Kick_Punch.wav", path: "kick", kind: "audio", extension: "wav", children: [] },
                { name: "Tight_Snare_01.wav", path: "snare", kind: "audio", extension: "wav", children: [] },
                { name: "Crispy_Hat_Closed.wav", path: "hat", kind: "audio", extension: "wav", children: [] },
                { name: "Studio_Clap_Wide.wav", path: "clap", kind: "audio", extension: "wav", children: [] },
              ],
            },
            {
              name: "Synths",
              path: "/factory/synths",
              kind: "folder",
              extension: null,
              children: [
                { name: "Analog_Bass_A2.wav", path: "bass", kind: "audio", extension: "wav", children: [] },
                { name: "Pluck_Lead_C5.wav", path: "lead", kind: "audio", extension: "wav", children: [] },
              ],
            },
          ],
        },
      ],
    };
  },

  /** Note keys typed while a plugin's own window has focus (desktop app only). */
  onPluginKey(cb: (key: PluginKey) => void): () => void {
    if (!isTauri) return () => {};
    let unlisten: UnlistenFn | null = null;
    let active = true;
    void listen<PluginKey>("plugin-key", (ev) => {
      if (active) cb(ev.payload);
    }).then((fn) => {
      if (!active) fn();
      else unlisten = fn;
    });
    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  },

  subscribeTelemetry(cb: (t: Telemetry) => void): () => void {
    if (isTauri) {
      let unlisten: UnlistenFn | null = null;
      let active = true;
      void listen<Telemetry>("daw-telemetry", (ev) => {
        if (active) cb(ev.payload);
      }).then((fn) => {
        if (!active) fn();
        else unlisten = fn;
      });
      return () => {
        active = false;
        if (unlisten) unlisten();
      };
    }

    // Browser preview loop with lightweight WebAudio playback
    let lastTime = performance.now();
    const timer = window.setInterval(() => {
      const now = performance.now();
      const dt = (now - lastTime) / 1000;
      lastTime = now;
      const activePat = mockProject.patterns[mockProject.active_pattern] ?? mockProject.patterns[0];
      let numSteps = Math.max(mockMinLoop, patternLoopSteps(activePat));
      if (mockSongMode) {
        numSteps = mockSongLength();
      }

      if (mockPlaying && numSteps > 0) {
        const bpm = mockSongMode ? songTime(mockProject).bpmAt(mockPlayhead / 16) : mockProject.bpm;
        const stepsPerSec = (bpm / 60) * 4;
        const [from, to] = (mockSongMode && mockSongLoop) || [0, numSteps];
        const end = mockPlayhead < to ? Math.min(to, numSteps) : numSteps;
        mockPlayhead += dt * stepsPerSec;
        if (mockPlayhead >= end) mockPlayhead = from + ((mockPlayhead - end) % Math.max(1, end - from));
        const curStep = Math.floor(mockPlayhead);
        if (curStep !== mockLastStep) {
          mockLastStep = curStep;
          // What sounds on this step: the looping pattern, or, like the real engine, every
          // audible clip under the playhead (clips on different tracks layer).
          const plays: { pat: Pattern; local: number }[] = [];
          if (mockSongMode) {
            const bar = mockPlayhead / 16;
            for (const c of mockProject.arrangement) {
              if (c.muted || mockProject.muted_tracks.includes(c.track)) continue;
              if (bar < c.bar || bar >= c.bar + c.length_bars) continue;
              const pat = mockProject.patterns[c.pattern];
              if (!pat) continue;
              plays.push({ pat, local: Math.floor((mockPlayhead - c.bar * 16) % patternLoopSteps(pat)) });
            }
          } else if (activePat) {
            plays.push({ pat: activePat, local: curStep });
          }
          const stepSec = 60 / bpm / 4;
          const anySolo = mockProject.channels.some((c) => c.solo);
          for (const { pat, local } of plays) {
            for (const ch of mockProject.channels) {
              if (ch.muted || (anySolo && !ch.solo)) continue;
              const chVolume =
                (mockSongMode ? automatedValue(mockProject.automation, { kind: "channel_volume", channel: ch.id }, mockPlayhead / 16) : null) ?? ch.volume;
              const tr = pat.tracks.find((t) => t.channel_id === ch.id);
              if (!tr) continue;
              const cell = tr.steps[local];
              if (cell?.active) {
                auditionSynthPreview(ch.name, cell.note, { gain: chVolume * cell.velocity });
              }
              // Piano-roll notes that start inside this step (sub-step starts are delayed).
              for (const n of tr.notes) {
                const off = n.start_step - local;
                if (off < 0 || off >= 1) continue;
                const play = () =>
                  auditionSynthPreview(ch.name, n.pitch, {
                    gain: chVolume * n.velocity,
                    length: n.duration_steps * stepSec,
                  });
                if (off === 0) play();
                else window.setTimeout(play, off * stepSec * 1000);
              }
            }
          }
        }
      }

      const phase = now * 0.012;
      const level = mockPlaying ? 0.45 + 0.35 * Math.abs(Math.sin(phase * 1.4)) : 0;
      const scope = Array.from({ length: 128 }, (_, i) =>
        mockPlaying
          ? Math.sin(i * 0.25 + phase) * level * 0.6 + Math.sin(i * 0.52 - phase) * 0.15
          : 0
      );

      const spectrum = Array.from({ length: 64 }, (_, i) => {
        if (!mockPlaying) return 0;
        const f = i / 64;
        const bass = Math.exp(-Math.pow((f - 0.14) * 7, 2)) * level * 0.85;
        const mid = Math.exp(-Math.pow((f - 0.48) * 5, 2)) * level * 0.52;
        const hi = Math.exp(-Math.pow((f - 0.82) * 8, 2)) * level * 0.36;
        return Math.min(1, bass + mid + hi + Math.abs(Math.sin(phase * 0.9 + i * 0.7)) * 0.08 * level);
      });

      {
        const target = mockPlaying ? -22 + 12 * level : LUFS_FLOOR;
        mockLoud.momentary = mockLoud.momentary <= LUFS_FLOOR ? target : mockLoud.momentary + (target - mockLoud.momentary) * 0.35;
        mockLoud.shortTerm = mockLoud.shortTerm <= LUFS_FLOOR || target <= LUFS_FLOOR ? target : mockLoud.shortTerm + (target - mockLoud.shortTerm) * 0.03;
        if (mockPlaying) {
          mockLoud.energy += Math.pow(10, mockLoud.momentary / 10);
          mockLoud.blocks += 1;
          mockLoud.integrated = 10 * Math.log10(mockLoud.energy / mockLoud.blocks);
        }
      }

      cb({
        lufs_momentary: mockLoud.momentary,
        lufs_short_term: mockLoud.shortTerm,
        lufs_integrated: mockLoud.integrated,
        playhead_step: mockPlayhead,
        is_playing: mockPlaying,
        song_mode: mockSongMode,
        peak_left: level,
        peak_right: level * 0.94,
        sample_rate: 48000,
        device_name: MOCK_DEVICE,
        scope,
        spectrum,
        channel_peaks: mockProject.channels.map((c) => [
          c.id,
          mockPlaying && !c.muted ? level * c.volume * 0.9 : 0,
        ]),
        insert_peaks: mockProject.mixer.map((ins, i) => {
          if (!mockPlaying || ins.muted) return 0;
          const feeding = mockProject.channels.filter((c) => c.mixer_track === i + 1 && !c.muted);
          return feeding.length ? Math.min(1, level * ins.volume * Math.max(...feeding.map((c) => c.volume)) * 0.9) : 0;
        }),
      });
    }, 24);
    return () => window.clearInterval(timer);
  },

  /** Stores the playlist; in song mode the engine plays it. */
  async setArrangement(arrangement: ArrangementClip[], mutedTracks: number[]) {
    if (isTauri) return invoke<void>("set_arrangement", { arrangement, mutedTracks });
    mockProject.arrangement = arrangement;
    mockProject.muted_tracks = mutedTracks;
  },

  /** Stores the automation curves; in song mode the engine applies them. */
  async setAutomation(automation: AutomationClip[]) {
    if (isTauri) return invoke<void>("set_automation", { automation });
    mockProject.automation = automation;
  },

  /** Stores the named parts of the song. */
  async setMarkers(markers: SongMarker[]) {
    if (isTauri) return invoke<void>("set_markers", { markers });
    mockProject.markers = markers;
  },

  async setSongMode(song: boolean) {
    if (isTauri) return invoke<void>("set_song_mode", { song });
    if (song !== mockSongMode) mockPlayhead = 0;
    mockSongMode = song;
  },

  /** Moves the playhead, in steps (a song position in song mode). */
  async setPosition(step: number) {
    if (isTauri) return invoke<void>("set_position", { step });
    const len = mockSongMode ? mockSongLength() : 16;
    mockPlayhead = len > 0 ? Math.max(0, step) % len : 0;
    mockLastStep = -1;
  },

  /** Repeats a part of the song, in steps. Null plays all of it. */
  async setSongLoop(range: [number, number] | null) {
    if (isTauri) return invoke<void>("set_song_loop", { range });
    mockSongLoop = range;
  },

  /** Asks where to save, then renders in the background. Resolves to the path, or null if cancelled. */
  async exportSong(options: ExportOptions): Promise<string | null> {
    if (isTauri) {
      // Stems are WAV files, one per mixer track, in a folder the user picks.
      if (options.format === "stems") {
        return invoke<string | null>("export_stems", { options: { bits: options.bits, sample_rate: options.sample_rate } });
      }
      return invoke<string | null>("export_song", { options });
    }
    throw new Error("Export runs in the desktop app (npm run tauri:dev), not the browser preview");
  },

  async cancelExport() {
    if (isTauri) return invoke<void>("cancel_export");
  },

  /** Opens the folder of the last export, with the file selected. */
  async showExport() {
    if (isTauri) return invoke<void>("show_export");
  },

  /** Stops the running export and closes the window. */
  async quitAnyway() {
    if (isTauri) return invoke<void>("quit_anyway");
  },

  /** Replaces an instrument by a recording of it. Null if it was cancelled (`cancelExport`). */
  async freezeChannel(channelId: number): Promise<Project | null> {
    if (isTauri) return invoke<Project | null>("freeze_channel", { channelId });
    throw "Freezing needs the desktop app";
  },

  async unfreezeChannel(channelId: number): Promise<Project> {
    if (isTauri) return invoke<Project>("unfreeze_channel", { channelId });
    throw "Freezing needs the desktop app";
  },

  onFreezeProgress(cb: (p: number) => void): () => void {
    if (!isTauri) return () => {};
    const stop = listen<number>("freeze-progress", (ev) => cb(ev.payload));
    return () => void stop.then((fn) => fn());
  },

  /** Export progress (0..1), then done, failed or cancelled. */
  onExportEvents(handlers: {
    progress: (p: number) => void;
    done: (r: ExportDone) => void;
    failed: (error: string) => void;
    cancelled: () => void;
    /** The window was asked to close, and stays because an export runs. */
    keepsOpen: () => void;
  }): () => void {
    if (!isTauri) return () => {};
    const stops: UnlistenFn[] = [];
    let active = true;
    const add = <T,>(name: string, cb: (payload: T) => void) =>
      void listen<T>(name, (ev) => {
        if (active) cb(ev.payload);
      }).then((fn) => (active ? stops.push(fn) : fn()));
    add<number>("export-progress", handlers.progress);
    add<ExportDone>("export-done", handlers.done);
    add<string>("export-failed", handlers.failed);
    add<null>("export-cancelled", handlers.cancelled);
    add<null>("export-keeps-open", handlers.keepsOpen);
    return () => {
      active = false;
      stops.forEach((fn) => fn());
    };
  },

  async setPlaying(playing: boolean) {
    if (isTauri) return invoke<void>("set_playing", { playing });
    mockPlaying = playing;
    if (!playing) mockLastStep = -1;
  },

  async stopPlayback() {
    if (isTauri) return invoke<void>("stop_playback");
    mockPlaying = false;
    mockPlayhead = mockSongMode ? (mockSongLoop?.[0] ?? 0) : 0;
    mockLastStep = -1;
  },

  /** The song's first tempo and its changes. Resolves to the project if frozen instruments had to wake up for it. */
  async setTempo(bpm: number, changes: TimeChange[]): Promise<Project | null> {
    if (isTauri) return invoke<Project | null>("set_tempo", { bpm, changes });
    mockProject.bpm = bpm;
    mockProject.time_changes = changes;
    return null;
  },

  async setProjectName(name: string): Promise<string> {
    if (isTauri) return invoke<string>("set_project_name", { name });
    const clean = name.trim();
    if (clean) mockProject.name = clean.slice(0, 80);
    return mockProject.name;
  },

  async setSwing(swing: number): Promise<number> {
    if (isTauri) return invoke<number>("set_swing", { swing });
    mockProject.swing = Math.min(0.45, Math.max(0, swing));
    return mockProject.swing;
  },

  async setMasterVolume(volume: number): Promise<number> {
    if (isTauri) return invoke<number>("set_master_volume", { volume });
    mockProject.master_volume = Math.min(1.5, Math.max(0, volume));
    return mockProject.master_volume;
  },

  async setMetronome(enabled: boolean): Promise<boolean> {
    if (isTauri) return invoke<boolean>("set_metronome", { enabled });
    mockProject.metronome = enabled;
    return enabled;
  },

  async renamePattern(index: number, name: string): Promise<Project> {
    if (isTauri) return invoke<Project>("rename_pattern", { index, name });
    const pat = mockProject.patterns[index];
    if (pat && name.trim()) pat.name = name.trim();
    return structuredClone(mockProject);
  },

  async deletePattern(index: number): Promise<Project> {
    if (isTauri) return invoke<Project>("delete_pattern", { index });
    if (mockProject.patterns.length <= 1) throw new Error("A project needs at least one pattern");
    mockProject.patterns.splice(index, 1);
    mockProject.arrangement = mockProject.arrangement
      .filter((c) => c.pattern !== index)
      .map((c) => (c.pattern > index ? { ...c, pattern: c.pattern - 1 } : c));
    if (mockProject.active_pattern > index || mockProject.active_pattern >= mockProject.patterns.length) {
      mockProject.active_pattern = Math.max(0, mockProject.active_pattern - 1);
    }
    return structuredClone(mockProject);
  },

  async selectPattern(index: number): Promise<Project> {
    if (isTauri) return invoke<Project>("select_pattern", { index });
    mockProject.active_pattern = index;
    return structuredClone(mockProject);
  },

  async cloneActivePattern(): Promise<Project> {
    if (isTauri) return invoke<Project>("clone_active_pattern");
    const cloned = structuredClone(mockProject.patterns[mockProject.active_pattern]);
    cloned.name = `Pattern ${mockProject.patterns.length + 1}`;
    mockProject.patterns.push(cloned);
    mockProject.active_pattern = mockProject.patterns.length - 1;
    return structuredClone(mockProject);
  },

  async setPatternSteps(numSteps: number): Promise<Project> {
    if (isTauri) return invoke<Project>("set_pattern_steps", { numSteps });
    const pat = mockProject.patterns[mockProject.active_pattern];
    pat.num_steps = numSteps;
    for (const t of pat.tracks) {
      while (t.steps.length < numSteps) t.steps.push({ active: false, velocity: 0.85, note: 60 });
      t.steps.length = numSteps;
    }
    return structuredClone(mockProject);
  },

  async clearActivePattern(): Promise<Project> {
    if (isTauri) return invoke<Project>("clear_active_pattern");
    const pat = mockProject.patterns[mockProject.active_pattern];
    for (const t of pat.tracks) {
      t.steps.forEach((s) => (s.active = false));
      t.notes = [];
    }
    return structuredClone(mockProject);
  },

  async addChannel(pluginId: string, customName?: string): Promise<Project> {
    if (isTauri) return invoke<Project>("add_channel", { pluginId, customName: customName ?? null });
    if (pluginId.startsWith("ext.")) {
      throw new Error("VST plugins load in the desktop app (npm run tauri:dev), not the browser preview");
    }
    const plug = MOCK_PLUGINS.find((p) => p.id === pluginId);
    if (!plug) throw new Error(`Plugin '${pluginId}' requires VST2/VST3 Phase 2 loader.`);
    const id = mockProject.next_channel_id++;
    const colors: [number, number, number][] = [
      [224, 106, 78], [232, 166, 62], [104, 184, 146], [186, 124, 158],
      [98, 168, 212], [158, 188, 84], [214, 134, 82], [148, 142, 198],
    ];
    mockProject.channels.push({
      id,
      name: customName ?? plug.name,
      plugin_id: pluginId,
      color: colors[id % colors.length],
      volume: 0.82,
      pan: 0,
      muted: false,
      solo: false,
      param_values: plug.params.map((p) => [p.id, p.default_value]),
      mixer_track: freeMixerTrack(mockProject),
    });
    for (const p of mockProject.patterns) {
      p.tracks.push({
        channel_id: id,
        steps: Array.from({ length: p.num_steps }, () => ({ active: false, velocity: 0.85, note: 60 })),
        notes: [],
      });
    }
    return structuredClone(mockProject);
  },

  async addSampleChannel(path: string, customName?: string): Promise<Project> {
    if (isTauri) return invoke<Project>("add_sample_channel", { path, customName: customName ?? null });
    const plug = MOCK_PLUGINS.find((p) => p.id === SAMPLER_ID)!;
    const id = mockProject.next_channel_id++;
    const name = customName ?? (path.split(/[\\/]/).pop() ?? "Sample").replace(/\.[^.]+$/, "").replace(/_/g, " ");
    mockProject.channels.push({
      id,
      name,
      plugin_id: SAMPLER_ID,
      color: [148, 142, 198],
      volume: 0.82,
      pan: 0,
      muted: false,
      solo: false,
      param_values: plug.params.map((p) => [p.id, p.default_value]),
      mixer_track: freeMixerTrack(mockProject),
      sample_path: path,
    });
    for (const pat of mockProject.patterns) {
      pat.tracks.push({
        channel_id: id,
        steps: Array.from({ length: pat.num_steps }, () => ({ active: false, velocity: 0.85, note: 60 })),
        notes: [],
      });
    }
    return structuredClone(mockProject);
  },

  /** Length of a sampler channel's file in seconds, and the tempo it seems to have. */
  async sampleInfo(channelId: number): Promise<{ duration: number; tempo: number | null }> {
    if (isTauri) return invoke("sample_info", { channelId });
    const path = mockProject.channels.find((c) => c.id === channelId)?.sample_path;
    if (!path) throw new Error("This channel doesn't play a sample");
    return { duration: (await getSynthPeaks(path)).duration, tempo: null };
  },

  /** Where the hits in a sample are, in seconds. `sensitivity` is 0 to 1. */
  async detectSlices(channelId: number, sensitivity: number): Promise<number[]> {
    if (isTauri) return invoke("detect_slices", { channelId, sensitivity });
    // The preview has no recordings to listen to: cut evenly.
    const { duration } = await dawBridge.sampleInfo(channelId);
    const parts = Math.round(2 + sensitivity * 14);
    return Array.from({ length: parts }, (_, i) => (i * duration) / parts);
  },

  async setSampleStretch(channelId: number, stretch: SampleStretch | null): Promise<Project> {
    if (isTauri) return invoke<Project>("set_sample_stretch", { channelId, stretch });
    const ch = mockProject.channels.find((c) => c.id === channelId);
    if (ch) ch.stretch = stretch;
    return structuredClone(mockProject);
  },

  /** Cuts a sample and writes one note per slice to the active pattern. */
  async sliceToPattern(channelId: number, slices: number[]): Promise<{ project: Project; channel_id: number }> {
    if (isTauri) return invoke("slice_to_pattern", { channelId, slices });
    const ch = mockProject.channels.find((c) => c.id === channelId);
    if (!ch) throw new Error("That channel is gone");
    const { duration } = await dawBridge.sampleInfo(channelId);
    const steps = (seconds: number) => (seconds * stretchRatio(ch, mockProject.bpm) * mockProject.bpm * 4) / 60;
    ch.slices = slices;
    const pattern = mockProject.patterns[mockProject.active_pattern];
    let track = pattern.tracks.find((t) => t.channel_id === channelId);
    if (!track) {
      track = { channel_id: channelId, steps: [], notes: [] };
      pattern.tracks.push(track);
    }
    track.steps.forEach((s) => (s.active = false));
    track.notes = slices.map((at, i) => ({
      id: mockProject.next_note_id++,
      pitch: 60 + i,
      start_step: steps(at),
      duration_steps: Math.max(0.125, steps((slices[i + 1] ?? duration) - at)),
      velocity: 0.9,
    }));
    return { project: structuredClone(mockProject), channel_id: channelId };
  },

  async dropSampleToArrangement(
    path: string,
    customName: string | undefined,
    track: number,
    bar: number
  ): Promise<Project> {
    if (isTauri) return invoke<Project>("drop_sample_to_arrangement", { path, customName, track, bar });
    const cleanName = (customName ?? path.split(/[\\/]/).pop() ?? "Sample")
      .replace(/\.[^.]+$/, "")
      .replace(/_/g, " ");
    let ch = mockProject.channels.find((c) => c.sample_path === path);
    if (!ch) {
      await dawBridge.addSampleChannel(path, cleanName);
      ch = mockProject.channels[mockProject.channels.length - 1];
    }
    let patIdx = mockProject.patterns.findIndex((p) => p.name === cleanName);
    if (patIdx < 0) {
      const noteId = mockProject.next_note_id++;
      mockProject.patterns.push({
        name: cleanName,
        num_steps: 16,
        tracks: mockProject.channels.map((c) => ({
          channel_id: c.id,
          steps: Array.from({ length: 16 }, () => ({ active: false, velocity: 0.85, note: 60 })),
          notes: c.id === ch!.id ? [{ id: noteId, pitch: 60, start_step: 0, duration_steps: 4, velocity: 0.9 }] : [],
        })),
      });
      patIdx = mockProject.patterns.length - 1;
    }
    const clipId = Math.max(0, ...mockProject.arrangement.map((c) => c.id)) + 1;
    mockProject.arrangement.push({
      id: clipId,
      track,
      bar: Math.max(0, bar),
      pattern: patIdx,
      length_bars: 1,
      muted: false,
    });
    return structuredClone(mockProject);
  },


  async dropPluginToArrangement(
    pluginId: string,
    customName: string | undefined,
    track: number,
    bar: number
  ): Promise<Project> {
    if (isTauri) return invoke<Project>("drop_plugin_to_arrangement", { pluginId, customName, track, bar });
    const cleanName = customName ?? pluginId;
    let ch = mockProject.channels.find((c) => c.plugin_id === pluginId && c.name === cleanName);
    if (!ch) {
      await dawBridge.addChannel(pluginId, cleanName);
      ch = mockProject.channels[mockProject.channels.length - 1];
    }
    let patIdx = mockProject.patterns.findIndex((p) => p.name === cleanName);
    if (patIdx < 0) {
      const noteId = mockProject.next_note_id++;
      mockProject.patterns.push({
        name: cleanName,
        num_steps: 16,
        tracks: mockProject.channels.map((c) => ({
          channel_id: c.id,
          steps: Array.from({ length: 16 }, () => ({ active: false, velocity: 0.85, note: 60 })),
          notes: c.id === ch!.id ? [{ id: noteId, pitch: 60, start_step: 0, duration_steps: 4, velocity: 0.9 }] : [],
        })),
      });
      patIdx = mockProject.patterns.length - 1;
    }
    const clipId = Math.max(0, ...mockProject.arrangement.map((c) => c.id)) + 1;
    mockProject.arrangement.push({
      id: clipId,
      track,
      bar: Math.max(0, bar),
      pattern: patIdx,
      length_bars: 1,
      muted: false,
    });
    return structuredClone(mockProject);
  },

  async replaceChannelSample(channelId: number, path: string, customName?: string): Promise<Project> {
    if (isTauri) return invoke<Project>("replace_channel_sample", { channelId, path, customName });
    const cleanName = (customName ?? path.split(/[\\/]/).pop() ?? "Sample")
      .replace(/\.[^.]+$/, "")
      .replace(/_/g, " ");
    const ch = mockProject.channels.find((c) => c.id === channelId);
    if (ch) {
      ch.name = cleanName;
      ch.plugin_id = SAMPLER_ID;
      ch.sample_path = path;
      ch.param_values = [];
    }
    return structuredClone(mockProject);
  },

  async replaceChannelPlugin(channelId: number, pluginId: string, customName?: string): Promise<Project> {
    if (isTauri) return invoke<Project>("replace_channel_plugin", { channelId, pluginId, customName });
    const ch = mockProject.channels.find((c) => c.id === channelId);
    if (ch) {
      ch.name = customName ?? pluginId;
      ch.plugin_id = pluginId;
      ch.sample_path = null;
      ch.param_values = [];
    }
    return structuredClone(mockProject);
  },

  /** Copies channels (sound, mix, routing, steps and notes); each copy follows its source. */
  async duplicateChannels(channelIds: number[]): Promise<Project> {
    if (isTauri) return invoke<Project>("duplicate_channels", { channelIds });
    for (const srcId of channelIds) {
      const idx = mockProject.channels.findIndex((c) => c.id === srcId);
      if (idx < 0) continue;
      const src = mockProject.channels[idx];
      const id = mockProject.next_channel_id++;
      const base = src.name.replace(/ \d+$/, "");
      let n = 2;
      while (mockProject.channels.some((c) => c.name === `${base} ${n}`)) n++;
      mockProject.channels.splice(idx + 1, 0, { ...structuredClone(src), id, name: `${base} ${n}`, frozen: null });
      for (const pat of mockProject.patterns) {
        const tr = pat.tracks.find((t) => t.channel_id === srcId);
        const copy = tr
          ? { ...structuredClone(tr), channel_id: id }
          : { channel_id: id, steps: Array.from({ length: pat.num_steps }, () => ({ active: false, velocity: 0.8, note: 60 })), notes: [] };
        copy.notes = copy.notes.map((note) => ({ ...note, id: mockProject.next_note_id++ }));
        pat.tracks.push(copy);
      }
    }
    return structuredClone(mockProject);
  },

  /** Output devices, the one picked and the one in use. */
  async listAudioOutputs(): Promise<AudioOutputs> {
    if (isTauri) return invoke<AudioOutputs>("list_audio_outputs");
    return { devices: [MOCK_DEVICE], selected: null, current: MOCK_DEVICE, sample_rate: 48000 };
  },

  /** Plays through `name`, or with null through the system default (following it). */
  async setAudioOutput(name: string | null): Promise<AudioOutputs> {
    if (isTauri) return invoke<AudioOutputs>("set_audio_output", { name });
    return { devices: [MOCK_DEVICE], selected: name, current: MOCK_DEVICE, sample_rate: 48000 };
  },

  /* ---- recording (the browser preview has no audio input) ---- */

  async listAudioInputs(): Promise<AudioInput[]> {
    if (isTauri) return invoke<AudioInput[]>("list_audio_inputs");
    return [];
  },

  /** Opens the microphone, or applies changed settings. `insert` is the mixer track it goes through. */
  async openAudioInput(settings: InputSettings): Promise<{ name: string; insert: number | null }> {
    if (isTauri) return invoke<{ name: string; insert: number | null }>("open_audio_input", { settings });
    throw NEEDS_DESKTOP;
  },

  async closeAudioInput(): Promise<void> {
    if (isTauri) return invoke<void>("close_audio_input");
  },

  async startRecording(request: RecordRequest): Promise<void> {
    if (isTauri) return invoke<void>("start_recording", { request });
    throw NEEDS_DESKTOP;
  },

  /** Ends the recording and puts it on the playlist. */
  async stopRecording(): Promise<Recorded> {
    if (isTauri) return invoke<Recorded>("stop_recording");
    throw NEEDS_DESKTOP;
  },

  /** Takes the last take off the playlist and puts back what it replaced. The file stays. */
  async discardLastTake(): Promise<{ project: Project; file: string }> {
    if (isTauri) return invoke<{ project: Project; file: string }>("discard_last_take");
    throw NEEDS_DESKTOP;
  },

  /** Plays clicks and listens for them with the open microphone: how late recordings come in, in ms. */
  async measureRecordDelay(): Promise<number> {
    if (isTauri) return invoke<number>("measure_record_delay");
    throw NEEDS_DESKTOP;
  },

  async vocalChains(): Promise<VocalChain[]> {
    if (isTauri) return invoke<VocalChain[]>("vocal_chains");
    return MOCK_VOCAL_CHAINS;
  },

  /** Puts a ready-made chain on a mixer track, or with null takes the vocal effects off it. */
  async applyVocalChain(bus: number, chain: string | null): Promise<Project> {
    if (isTauri) return invoke<Project>("apply_vocal_chain", { bus, chain });
    const names = MOCK_VOCAL_CHAINS.find((c) => c.id === chain)?.effects ?? [];
    const slots = names.flatMap((name) => {
      const desc = MOCK_VOCAL_FX.find((p) => p.name === name);
      if (!desc) return [];
      const param_values = desc.params.map((p) => [p.id, p.default_value] as [number, number]);
      return [{ plugin_id: desc.id, name, enabled: true, param_values }];
    });
    const others = (mockProject.mixer[bus - 1].effects ?? []).filter((fx) => fx && !MOCK_VOCAL_FX.some((p) => p.id === fx.plugin_id));
    mockProject.mixer[bus - 1].effects = Array.from({ length: 8 }, (_, i) => [...slots, ...others][i] ?? null);
    return structuredClone(mockProject);
  },

  /** The song's key as values for Ghostnote Tune, or null if it has too few notes to tell. */
  async detectSongKey(): Promise<{ key: number; scale: number } | null> {
    if (isTauri) return invoke<{ key: number; scale: number } | null>("detect_song_key");
    return { key: 9, scale: 2 };
  },

  /** Live values of an effect: what they mean depends on the effect. */
  async getFxMeters(bus: number, slot: number): Promise<[number, number, number, number]> {
    if (isTauri) return invoke<[number, number, number, number]>("get_fx_meters", { bus, slot });
    return [0, 0, 0, 0];
  },

  async removeChannel(channelId: number): Promise<Project> {
    if (isTauri) return invoke<Project>("remove_channel", { channelId });
    mockProject.channels = mockProject.channels.filter((c) => c.id !== channelId);
    return structuredClone(mockProject);
  },

  async setChannelMix(channelId: number, volume: number, pan: number, muted: boolean, solo: boolean) {
    if (isTauri) return invoke<void>("set_channel_mix", { channelId, volume, pan, muted, solo });
    const ch = mockProject.channels.find((c) => c.id === channelId);
    if (ch) {
      ch.volume = volume;
      ch.pan = pan;
      ch.muted = muted;
      ch.solo = solo;
    }
  },

  async setChannelRoute(channelId: number, mixerTrack: number | null): Promise<Project> {
    if (isTauri) return invoke<Project>("set_channel_route", { channelId, mixerTrack });
    const ch = mockProject.channels.find((c) => c.id === channelId);
    if (ch) ch.mixer_track = mixerTrack;
    return structuredClone(mockProject);
  },

  async setInsertMix(track: number, insert: MixerInsert) {
    if (isTauri) {
      return invoke<void>("set_insert_mix", {
        track,
        volume: insert.volume,
        pan: insert.pan,
        muted: insert.muted,
        solo: insert.solo,
      });
    }
    const prev = mockProject.mixer[track - 1];
    mockProject.mixer[track - 1] = { ...prev, ...insert };
  },

  /** Sends a mixer track into another one, or with null to the master. */
  async setInsertOutput(track: number, output: number | null): Promise<Project> {
    if (isTauri) return invoke<Project>("set_insert_output", { track, output });
    if (output !== null) mockConnect(track, output);
    mockProject.mixer[track - 1].output = output;
    return structuredClone(mockProject);
  },

  /** Puts a mixer track into a new group. */
  async createGroup(track: number): Promise<Project> {
    if (isTauri) return invoke<Project>("create_group", { track });
    const { channels, mixer } = mockProject;
    const free = [...allTracks].reverse().find((t) => {
      const ins = mixer[t - 1];
      const bare = !ins.output && !ins.sends?.length && !ins.effects?.some(Boolean);
      return t !== track && bare && !isFed(mixer, t) && !channels.some((c) => c.mixer_track === t);
    });
    if (!free) throw new Error("Every mixer track is in use");
    let n = 1;
    while (mixer.some((m) => m.name === `Group ${n}`)) n++;
    mixer[free - 1].name = `Group ${n}`;
    mixer[free - 1].output = mixer[track - 1].output;
    mixer[track - 1].output = free;
    return structuredClone(mockProject);
  },

  /** Adds a send or changes its level; null takes it away. */
  async setInsertSend(track: number, target: number, level: number | null): Promise<Project> {
    if (isTauri) return invoke<Project>("set_insert_send", { track, target, level });
    const ins = mockProject.mixer[track - 1];
    const others = (ins.sends ?? []).filter((s) => s.target !== target);
    if (level !== null) mockConnect(track, target);
    ins.sends = level === null ? others : [...others, { target, level }];
    return structuredClone(mockProject);
  },

  /** For dragging a send's knob. */
  async setInsertSendLevel(track: number, target: number, level: number): Promise<void> {
    if (isTauri) return invoke<void>("set_insert_send_level", { track, target, level });
    const send = mockProject.mixer[track - 1].sends?.find((s) => s.target === target);
    if (send) send.level = level;
  },

  async setInsertName(track: number, name: string | null): Promise<Project> {
    if (isTauri) return invoke<Project>("set_insert_name", { track, name });
    mockProject.mixer[track - 1].name = name;
    return structuredClone(mockProject);
  },

  /** Makes an effect listen to a mixer track, or with null to its own input. */
  async setFxSidechain(bus: number, slot: number, source: number | null): Promise<Project> {
    if (isTauri) return invoke<Project>("set_fx_sidechain", { bus, slot, source });
    const fx = effectsOf(mockProject, bus)[slot];
    if (source !== null && bus > 0) mockConnect(source, bus);
    if (fx) fx.sidechain = source;
    return structuredClone(mockProject);
  },

  async setFxSlot(bus: number, slot: number, pluginId: string | null, customName?: string): Promise<Project> {
    if (isTauri) return invoke<Project>("set_fx_slot", { bus, slot, pluginId, customName });
    const list =
      bus === 0
        ? (mockProject.master_effects ??= Array.from({ length: 8 }, () => null))
        : (mockProject.mixer[bus - 1].effects ??= Array.from({ length: 8 }, () => null));
    if (!pluginId) {
      list[slot] = null;
    } else {
      const desc = MOCK_PLUGINS.find((p) => p.id === pluginId);
      list[slot] = {
        plugin_id: pluginId,
        name: customName ?? desc?.name ?? pluginId,
        enabled: true,
        param_values: desc ? desc.params.map((p) => [p.id, p.default_value] as [number, number]) : [],
        plugin_path: null,
      };
    }
    return structuredClone(mockProject);
  },

  async setFxEnabled(bus: number, slot: number, enabled: boolean): Promise<Project> {
    if (isTauri) return invoke<Project>("set_fx_enabled", { bus, slot, enabled });
    const list = bus === 0 ? mockProject.master_effects : mockProject.mixer[bus - 1]?.effects;
    if (list?.[slot]) list[slot]!.enabled = enabled;
    return structuredClone(mockProject);
  },

  async setFxParam(bus: number, slot: number, paramId: number, value: number): Promise<void> {
    if (isTauri) return invoke<void>("set_fx_param", { bus, slot, paramId, value });
    const list = bus === 0 ? mockProject.master_effects : mockProject.mixer[bus - 1]?.effects;
    const fx = list?.[slot];
    if (fx) {
      const idx = fx.param_values.findIndex(([id]) => id === paramId);
      if (idx >= 0) fx.param_values[idx] = [paramId, value];
      else fx.param_values.push([paramId, value]);
    }
  },

  async setFxMix(bus: number, slot: number, mix: number): Promise<void> {
    if (isTauri) return invoke<void>("set_fx_mix", { bus, slot, mix });
    const list = bus === 0 ? mockProject.master_effects : mockProject.mixer[bus - 1]?.effects;
    const fx = list?.[slot];
    if (fx) fx.mix = mix;
  },

  async moveFxSlot(bus: number, from: number, to: number): Promise<Project> {
    if (isTauri) return invoke<Project>("move_fx_slot", { bus, from, to });
    const list = bus === 0 ? mockProject.master_effects : mockProject.mixer[bus - 1]?.effects;
    if (list && from >= 0 && to >= 0 && from < list.length && to < list.length) {
      [list[from], list[to]] = [list[to], list[from]];
    }
    return structuredClone(mockProject);
  },

  async openFxEditor(bus: number, slot: number): Promise<void> {
    if (isTauri) return invoke<void>("open_fx_editor", { bus, slot });
    throw new Error("Plugin windows open in the desktop app (npm run tauri:dev), not the browser preview");
  },

  async setSpectrumBus(bus: number): Promise<void> {
    if (isTauri) return invoke<void>("set_spectrum_bus", { bus });
  },

  /** Starts the integrated loudness reading over. */
  async resetLoudness(): Promise<void> {
    if (isTauri) return invoke<void>("reset_loudness");
    mockLoud.integrated = LUFS_FLOOR;
    mockLoud.energy = 0;
    mockLoud.blocks = 0;
  },

  /** Opens the plugin's own editor window (VST channels, desktop app only). */
  async openPluginEditor(channelId: number): Promise<void> {
    if (isTauri) return invoke<void>("open_plugin_editor", { channelId });
    throw new Error("Plugin windows open in the desktop app (npm run tauri:dev), not the browser preview");
  },

  async setChannelParam(channelId: number, paramId: number, value: number) {
    if (isTauri) return invoke<void>("set_channel_param", { channelId, paramId, value });
    const ch = mockProject.channels.find((c) => c.id === channelId);
    if (ch) {
      const idx = ch.param_values.findIndex(([id]) => id === paramId);
      if (idx >= 0) ch.param_values[idx][1] = value;
      else ch.param_values.push([paramId, value]);
    }
  },

  async toggleStep(channelId: number, stepIndex: number, active: boolean, velocity?: number) {
    if (isTauri) return invoke<void>("toggle_step", { channelId, stepIndex, active, velocity: velocity ?? null });
    const pat = mockProject.patterns[mockProject.active_pattern];
    let tr = pat.tracks.find((t) => t.channel_id === channelId);
    if (!tr) {
      tr = {
        channel_id: channelId,
        steps: Array.from({ length: pat.num_steps }, () => ({ active: false, velocity: 0.85, note: 60 })),
        notes: [],
      };
      pat.tracks.push(tr);
    }
    if (tr.steps[stepIndex]) {
      tr.steps[stepIndex].active = active;
      if (velocity != null) tr.steps[stepIndex].velocity = velocity;
    }
  },

  async fillSteps(channelId: number, everyN: number): Promise<Project> {
    if (isTauri) return invoke<Project>("fill_steps", { channelId, everyN });
    const pat = mockProject.patterns[mockProject.active_pattern];
    const tr = pat.tracks.find((t) => t.channel_id === channelId);
    if (tr) tr.steps.forEach((s, i) => (s.active = i % everyN === 0));
    return structuredClone(mockProject);
  },

  async clearChannelSteps(channelId: number): Promise<Project> {
    if (isTauri) return invoke<Project>("clear_channel_steps", { channelId });
    const pat = mockProject.patterns[mockProject.active_pattern];
    const tr = pat.tracks.find((t) => t.channel_id === channelId);
    if (tr) tr.steps.forEach((s) => (s.active = false));
    return structuredClone(mockProject);
  },

  async updateChannelNotes(channelId: number, notes: PianoNote[]): Promise<Project> {
    if (isTauri) return invoke<Project>("update_channel_notes", { channelId, notes });
    const pat = mockProject.patterns[mockProject.active_pattern];
    let tr = pat.tracks.find((t) => t.channel_id === channelId);
    if (!tr) {
      tr = { channel_id: channelId, steps: makeSteps([]), notes: [] };
      pat.tracks.push(tr);
    }
    tr.notes = notes;
    return structuredClone(mockProject);
  },

  /** Plays a note. Returns the step of the pattern that was heard when it came. */
  async previewNoteOn(channelId: number, note: number, velocity: number): Promise<number> {
    if (isTauri) return invoke<number>("preview_note_on", { channelId, note, velocity });
    const ch = mockProject.channels.find((c) => c.id === channelId);
    auditionSynthPreview(ch?.name ?? "synth", note);
    return mockPlayhead;
  },

  /** Loops the pattern over at least this many steps while notes are recorded; 0 is its own length. */
  async setMinLoop(steps: number) {
    if (isTauri) return invoke<void>("set_min_loop", { steps });
    mockMinLoop = steps;
  },

  async previewNoteOff(channelId: number, note: number) {
    if (isTauri) return invoke<void>("preview_note_off", { channelId, note });
  },

  /** MIDI keyboards and controllers: the desktop app lists the system's ports, the browser asks Web MIDI. */
  async listMidiInputs(): Promise<string[]> {
    if (isTauri) return invoke<string[]>("list_midi_inputs");
    const access = await webMidiAccess();
    return access ? [...access.inputs.values()].map((i) => i.name ?? "MIDI input") : [];
  },

  /** Plays notes from the named input on the selected channel; null disconnects. */
  async connectMidiInput(name: string | null): Promise<string | null> {
    if (isTauri) return invoke<string | null>("connect_midi_input", { name });
    const access = await webMidiAccess();
    if (!access) throw new Error("This browser has no Web MIDI support. Try Chrome or Edge, or use the desktop app.");
    for (const input of access.inputs.values()) input.onmidimessage = null;
    if (name == null) return null;
    const input = [...access.inputs.values()].find((i) => i.name === name);
    if (!input) throw new Error(`MIDI input "${name}" is not connected`);
    input.onmidimessage = (ev) => {
      const msg = parseMidiMessage(ev.data ? [...ev.data] : []);
      if (!msg) return;
      if (msg.kind === "move") return midiMoveListeners.forEach((fn) => fn(msg));
      const ch = mockProject.channels.find((c) => c.id === midiTarget) ?? mockProject.channels[0];
      if (ch && msg.kind === "on") auditionSynthPreview(ch.name, msg.note);
      midiListeners.forEach((fn) => fn({ note: msg.note, velocity: msg.kind === "on" ? msg.velocity : 0, on: msg.kind === "on", channel_id: ch?.id ?? 0, step: mockPlayhead }));
    };
    return name;
  },

  /** The channel hardware notes play (the one selected in the app). */
  async setMidiTarget(channelId: number) {
    midiTarget = channelId;
    if (isTauri) return invoke<void>("set_midi_target", { channelId });
  },

  onMidiControl(cb: (e: MidiMove) => void): () => void {
    if (!isTauri) {
      midiMoveListeners.add(cb);
      return () => midiMoveListeners.delete(cb);
    }
    const stop = listen<MidiMove>("midi-control", (ev) => cb(ev.payload));
    return () => void stop.then((fn) => fn());
  },

  async setMidiControls(controls: MidiControl[]) {
    if (isTauri) return invoke<void>("set_midi_controls", { controls });
    mockProject.midi_controls = controls;
  },

  /** Notes arriving from hardware, for the activity light. */
  onMidiActivity(cb: (e: MidiActivity) => void): () => void {
    if (!isTauri) {
      midiListeners.add(cb);
      return () => midiListeners.delete(cb);
    }
    let stop: UnlistenFn | null = null;
    let active = true;
    void listen<MidiActivity>("midi-activity", (ev) => {
      if (active) cb(ev.payload);
    }).then((fn) => (active ? (stop = fn) : fn()));
    return () => {
      active = false;
      stop?.();
    };
  },

  /** Puts the project back to an earlier state (undo and redo). Resolves to the project as it is now. */
  async applyProject(project: Project): Promise<Project> {
    if (isTauri) return invoke<Project>("history_apply", { project });
    mockProject = structuredClone(project);
    return structuredClone(mockProject);
  },

  async newProject(): Promise<Project> {
    if (isTauri) return invoke<Project>("new_project");
    mockProject = makeStarterMockProject();
    mockProject.name = "New Project";
    mockProject.patterns.forEach((p) => p.tracks.forEach((t) => { t.steps.forEach((s) => (s.active = false)); t.notes = []; }));
    // An empty project, as in the desktop app: one pattern, nothing on the playlist.
    mockProject.patterns = mockProject.patterns.slice(0, 1);
    mockProject.active_pattern = 0;
    mockProject.arrangement = [];
    return structuredClone(mockProject);
  },

  /** Browser demo only: swap in one of the bundled songs. */
  async loadDemoSong(id: DemoSongId): Promise<Project> {
    mockProject = makeDemoProject(id);
    mockPlaying = false;
    mockPlayhead = 0;
    mockLastStep = -1;
    return structuredClone(mockProject);
  },

  async loadStarterProject(): Promise<Project> {
    if (isTauri) return invoke<Project>("load_starter_project");
    mockProject = makeDemoProject();
    return structuredClone(mockProject);
  },


  /** Writes the song, or the active pattern, as a .mid file. Resolves to the path, or null if cancelled. */
  async exportMidi(patternOnly: boolean): Promise<string | null> {
    if (isTauri) return invoke<string | null>("export_midi", { patternOnly });
    throw new Error("MIDI export runs in the desktop app (npm run tauri:dev), not the browser preview");
  },

  /** Adds a .mid file as a new pattern after the song. Resolves to null if the dialog was cancelled. */
  async importMidi(): Promise<{ project: Project; pattern: number; channels: number; warnings: string[] } | null> {
    if (isTauri) return invoke("import_midi");
    throw new Error("MIDI import runs in the desktop app (npm run tauri:dev), not the browser preview");
  },


  async listPlugins(): Promise<RescanResult> {
    if (isTauri) return invoke<RescanResult>("list_plugins");
    return { plugins: MOCK_PLUGINS, discovered_vst: MOCK_DISCOVERED_VST, message: "" };
  },

  async rescanPlugins(): Promise<RescanResult> {
    if (isTauri) return invoke<RescanResult>("rescan_plugins");
    return {
      plugins: MOCK_PLUGINS,
      discovered_vst: MOCK_DISCOVERED_VST,
      message: "Browser preview: 5 Built-in · 1 DSPF · 3 VST2/VST3 sample entries",
    };
  },

  async pluginFolders(): Promise<PluginFolder[]> {
    if (isTauri) return invoke<PluginFolder[]>("plugin_folders");
    return mockPluginFolders();
  },

  /** Asks for a folder and searches it too. `null` when the picker was cancelled. */
  async addPluginFolder(): Promise<PluginFolders | null> {
    if (isTauri) return invoke<PluginFolders | null>("add_plugin_folder_dialog");
    const path = window.prompt("Folder with VST2 / VST3 plugins (browser preview)");
    if (!path?.trim()) return null;
    mockExtraFolders.push(path.trim());
    return { folders: mockPluginFolders(), scan: await dawBridge.rescanPlugins() };
  },

  async removePluginFolder(path: string): Promise<PluginFolders> {
    if (isTauri) return invoke<PluginFolders>("remove_plugin_folder", { path });
    const i = mockExtraFolders.indexOf(path);
    if (i >= 0) mockExtraFolders.splice(i, 1);
    return { folders: mockPluginFolders(), scan: await dawBridge.rescanPlugins() };
  },

  async addSampleFolderDialog(): Promise<BrowserNode[]> {
    if (isTauri) return invoke<BrowserNode[]>("add_sample_folder_dialog");
    return [];
  },
};
