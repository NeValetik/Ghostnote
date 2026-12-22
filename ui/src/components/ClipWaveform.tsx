import React, { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getSynthPeaks, isTauri } from "../bridge";
import { SAMPLER_PARAM, stretchRatio, type Channel, type Pattern } from "../types";
import type { SongTime } from "../tempo/songTime";
import { sizeCanvas } from "./Waveform";
import { accent } from "../settings/accent";
import { useSetting } from "../settings/settings";
import "./audioClips.css";

const SAMPLER_ID = "org.depeche.sampler";

/** What an audio clip shows: a file, the part of it that plays, and how much longer it is played. */
export interface ClipSound {
  path: string;
  /** Start and end as fractions of the file. */
  from: number;
  to: number;
  reverse: boolean;
  ratio: number;
  /** Stretched to the song: a bar of it is always as wide. */
  follows: boolean;
}

/** The sound of a pattern that only plays one audio file from its start, or null. */
export function audioClipSound(pattern: Pattern, channels: Channel[], bpm: number): ClipSound | null {
  const channel = audioClipChannel(pattern, channels);
  if (!channel?.sample_path) return null;
  const value = (id: number, fallback: number) => channel.param_values.find(([p]) => p === id)?.[1] ?? fallback;
  const from = value(SAMPLER_PARAM.start, 0) / 100;
  return {
    path: channel.sample_path,
    from,
    to: Math.max(from, value(SAMPLER_PARAM.end, 100) / 100),
    reverse: value(SAMPLER_PARAM.reverse, 0) >= 0.5,
    ratio: stretchRatio(channel, bpm),
    follows: channel.stretch?.mode === "follow_tempo",
  };
}

export const audioClipPath = (pattern: Pattern, channels: Channel[]): string | null =>
  audioClipChannel(pattern, channels)?.sample_path || null;

function audioClipChannel(pattern: Pattern, channels: Channel[]): Channel | null {
  const used = pattern.tracks.filter((t) => t.notes.length > 0 || t.steps.some((s) => s.active));
  if (used.length !== 1) return null;
  const [track] = used;
  if (track.steps.some((s) => s.active) || track.notes.length !== 1) return null;
  const [note] = track.notes;
  if (note.start_step !== 0 || note.pitch !== 60) return null;
  const channel = channels.find((c) => c.id === track.channel_id);
  if (!channel || channel.plugin_id !== SAMPLER_ID) return null;
  // Its first note plays only the first slice.
  return channel.slices?.length ? null : channel;
}

/** Peak and RMS envelope of a file. Fine enough to stay a waveform when a whole song is zoomed in. */
interface Envelope {
  min: Float32Array;
  max: Float32Array;
  rms: Float32Array;
  duration: number;
}

const BUCKETS_PER_SECOND = 400;

function measure(buf: AudioBuffer): Envelope {
  const buckets = Math.max(512, Math.ceil(buf.duration * BUCKETS_PER_SECOND));
  const min = new Float32Array(buckets);
  const max = new Float32Array(buckets);
  const rms = new Float32Array(buckets);
  const channels = Array.from({ length: buf.numberOfChannels }, (_, c) => buf.getChannelData(c));
  const len = buf.length;
  let absMax = 0;
  for (let b = 0; b < buckets; b++) {
    const from = Math.min(len - 1, Math.floor((b / buckets) * len));
    const to = Math.min(len, Math.max(from + 1, Math.floor(((b + 1) / buckets) * len)));
    let lo = 0;
    let hi = 0;
    let sq = 0;
    for (const data of channels) {
      for (let i = from; i < to; i++) {
        const v = data[i];
        if (v < lo) lo = v;
        if (v > hi) hi = v;
        sq += v * v;
      }
    }
    min[b] = lo;
    max[b] = hi;
    rms[b] = Math.sqrt(sq / ((to - from) * channels.length));
    absMax = Math.max(absMax, -lo, hi);
  }
  if (absMax > 1e-4) {
    for (let b = 0; b < buckets; b++) {
      min[b] /= absMax;
      max[b] /= absMax;
      rms[b] /= absMax;
    }
  }
  return { min, max, rms, duration: buf.duration };
}

const cache = new Map<string, Promise<Envelope>>();

function loadEnvelope(path: string): Promise<Envelope> {
  const hit = cache.get(path);
  if (hit) return hit;
  const job = (async (): Promise<Envelope> => {
    if (!isTauri) {
      // No filesystem in the browser preview: draw the stand-in sound it plays instead.
      const p = await getSynthPeaks(path);
      return { ...p, rms: p.max.map((hi, i) => (hi - p.min[i]) * 0.3) };
    }
    const b64 = await invoke<string>("read_audio_file_base64", { path });
    const binary = atob(b64);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
    // An offline context decodes without opening an audio device.
    return measure(await new OfflineAudioContext(1, 1, 22050).decodeAudioData(bytes.buffer));
  })();
  job.catch(() => cache.delete(path));
  cache.set(path, job);
  return job;
}

function useEnvelope(path: string): Envelope | null {
  const [loaded, setLoaded] = useState<{ path: string; env: Envelope } | null>(null);
  useEffect(() => {
    let alive = true;
    loadEnvelope(path)
      .then((env) => alive && setLoaded({ path, env }))
      .catch(() => alive && setLoaded(null));
    return () => {
      alive = false;
    };
  }, [path]);
  return loaded?.path === path ? loaded.env : null;
}

const WHOLE = { from: 0, to: 1, reverse: false };

/** `at` says how far through the part that plays a pixel is, from 0 to 1. */
function draw(
  ctx: CanvasRenderingContext2D,
  env: Envelope,
  x0: number,
  x1: number,
  at: (px: number) => number,
  h: number,
  part: { from: number; to: number; reverse: boolean } = WHOLE,
) {
  const mid = h / 2;
  const amp = h * 0.48;
  const n = env.max.length;
  const body = new Path2D();
  const peaks = new Path2D();
  const place = (px: number) => (part.reverse ? part.to - at(px) * (part.to - part.from) : part.from + at(px) * (part.to - part.from));
  for (let x = Math.max(0, x0); x < x1 && at(x - x0) < 1; x++) {
    const [a, b] = [place(x - x0), place(x - x0 + 1)];
    const from = Math.max(0, Math.min(n - 1, Math.floor(Math.min(a, b) * n)));
    const to = Math.min(n, Math.max(from + 1, Math.floor(Math.max(a, b) * n)));
    let lo = 0;
    let hi = 0;
    let sq = 0;
    for (let i = from; i < to; i++) {
      if (env.min[i] < lo) lo = env.min[i];
      if (env.max[i] > hi) hi = env.max[i];
      sq += env.rms[i] * env.rms[i];
    }
    const r = Math.min(Math.sqrt(sq / (to - from)), hi, -lo);
    peaks.rect(x, mid - hi * amp, 1, Math.max(0.75, (hi - lo) * amp));
    if (r > 0) body.rect(x, mid - r * amp, 1, 2 * r * amp);
  }
  ctx.fillStyle = accent(0.5);
  ctx.fill(peaks);
  ctx.fillStyle = accent();
  ctx.fill(body);
}

interface ClipWaveformProps {
  sound: ClipSound;
  time: SongTime;
  /** Where the clip is in the song. */
  bar: number;
  /** Bars after which the pattern, and so the sample, starts again. */
  loopBars: number;
  /** How far into the sound the clip starts, in bars. */
  offsetBars: number;
  barPx: number;
  /** Shown until the file is decoded, and instead of the waveform if it can't be. */
  fallback: React.ReactNode;
}

/** An audio clip's waveform, to scale with the timeline: a short sound stops short of the clip's end. */
export const ClipWaveform: React.FC<ClipWaveformProps> = ({ sound, time, bar, loopBars, offsetBars, barPx, fallback }) => {
  const { path, from, to, reverse, ratio, follows } = sound;
  // Where it is only matters if the tempo changes under it.
  const even = follows || time.constant;
  const start = even ? 0 : bar;
  const env = useEnvelope(path);
  const boxRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const accentId = useSetting("appearance.accent");
  const ready = env !== null;

  useEffect(() => {
    const box = boxRef.current;
    if (!box) return;
    const observer = new ResizeObserver(() => setSize({ w: box.clientWidth, h: box.clientHeight }));
    observer.observe(box);
    return () => observer.disconnect();
  }, [ready]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !env || size.w <= 0 || size.h <= 0) return;
    const ctx = sizeCanvas(canvas, size.w, size.h);
    if (!ctx) return;
    ctx.clearRect(0, 0, size.w, size.h);
    const seconds = env.duration * (to - from) * ratio;
    const soundPx = Math.max(1, Math.round((seconds * time.bpmAt(0) * barPx) / 240));
    const loopPx = Math.max(1, Math.round(loopBars * barPx));
    for (let x = -Math.round(offsetBars * barPx); x < size.w; x += loopPx) {
      const began = start + x / barPx;
      const at = even ? (px: number) => px / soundPx : (px: number) => (time.secs(began + px / barPx) - time.secs(began)) / seconds;
      draw(ctx, env, x, Math.min(size.w, x + loopPx), at, size.h, { from, to, reverse });
    }
  }, [env, size, time, even, start, loopBars, offsetBars, barPx, from, to, reverse, ratio, accentId]);

  if (!env) return <>{fallback}</>;
  return (
    <div ref={boxRef} style={{ flex: 1, minHeight: 0, position: "relative", pointerEvents: "none" }}>
      <canvas ref={canvasRef} style={{ position: "absolute", inset: 0, width: "100%", height: "100%" }} />
    </div>
  );
};

/** The whole file as a small waveform, for the pattern picker. */
export const AudioThumb: React.FC<{ path: string; fallback: React.ReactNode }> = ({ path, fallback }) => {
  const env = useEnvelope(path);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [width, setWidth] = useState(0);
  const accentId = useSetting("appearance.accent");
  const ready = env !== null;

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const observer = new ResizeObserver(() => setWidth(canvas.clientWidth));
    observer.observe(canvas);
    return () => observer.disconnect();
  }, [ready]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !env || width <= 0) return;
    const h = canvas.clientHeight;
    const ctx = sizeCanvas(canvas, width, h);
    if (!ctx) return;
    ctx.clearRect(0, 0, width, h);
    draw(ctx, env, 0, width, (px) => px / width, h);
  }, [env, width, accentId]);

  if (!env) return <>{fallback}</>;
  return <canvas ref={canvasRef} className="picker-wave" aria-hidden />;
};
