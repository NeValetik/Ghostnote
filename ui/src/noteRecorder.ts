import { useCallback, useEffect, useRef, useState } from "react";
import { dawBridge } from "./bridge";
import { setRecordingNotes } from "./history";
import { getSetting } from "./settings/settings";
import { patternLoopSteps, type PianoNote, type Project } from "./types";

export interface NoteRecorder {
  on: boolean;
  /** Steps the pattern loops over at least, while recording. */
  minLoop: number;
  toggle: () => void;
  /** A key went down; `step` is the one heard in the pattern at that moment. */
  noteOn: (channelId: number, pitch: number, velocity: number, step: number | Promise<number>) => void;
  noteOff: (pitch: number) => void;
}

interface Host {
  project: Project | null;
  songMode: boolean;
  isPlaying: boolean;
  /** The microphone is being recorded: the transport belongs to that. */
  recording: boolean;
  play: () => void;
  setSongMode: (song: boolean) => void;
  onNotes: (notes: { channelId: number; note: PianoNote }[]) => void;
  onSetHint: (text: string) => void;
}

interface Held {
  channelId: number;
  velocity: number;
  step: Promise<number>;
  at: number;
}

const SHORTEST = 0.25;
/** Finished notes wait this long, so that one moved forward by the grid doesn't sound twice. */
const SETTLE_MS = 150;

/** Where a played note goes in a loop: the start on the grid (0 is none), the end inside the loop. */
export function placeNote(step: number, length: number, loop: number, grid: number): { start: number; length: number } {
  let start = grid > 0 ? Math.round(step / grid) * grid : Math.round(step * 64) / 64;
  // Just before the end of the loop means its first beat.
  if (start >= loop) start = 0;
  return { start, length: Math.min(Math.max(SHORTEST, length), loop - start) };
}

/** Records what is played on a MIDI or the computer keyboard into the pattern, round after round. */
export function useNoteRecorder(host: Host): NoteRecorder {
  const hostRef = useRef(host);
  hostRef.current = host;
  const [on, setOn] = useState(false);
  const [minLoop, setMinLoop] = useState(0);
  const live = useRef({ on: false, minLoop: 0, pattern: 0, startedAt: 0, count: 0, held: new Map<number, Held>(), pending: [] as Promise<void>[], done: [] as { channelId: number; note: PianoNote }[], timer: 0 });

  const loopSteps = () => {
    const p = hostRef.current.project;
    return Math.max(live.current.minLoop, patternLoopSteps(p?.patterns[p.active_pattern]));
  };

  const flush = useCallback(() => {
    const r = live.current;
    window.clearTimeout(r.timer);
    const p = hostRef.current.project;
    const list = r.done;
    r.done = [];
    if (!p || list.length === 0 || p.active_pattern !== r.pattern) return;
    let id = p.next_note_id;
    for (const t of p.patterns.flatMap((pat) => pat.tracks)) for (const n of t.notes) id = Math.max(id, n.id + 1);
    r.count += list.length;
    hostRef.current.onNotes(list.map(({ channelId, note }) => ({ channelId, note: { ...note, id: id++ } })));
  }, []);

  const noteOff = useCallback(
    (pitch: number) => {
      const r = live.current;
      const held = r.held.get(pitch);
      if (!held) return;
      r.held.delete(pitch);
      const bpm = hostRef.current.project?.bpm ?? 120;
      const length = ((performance.now() - held.at) / 60_000) * bpm * 4;
      const loop = loopSteps();
      const grid = Number(getSetting("notes.quantize"));
      const add = held.step.then((step) => {
        // Notes of the chord that started playback can come before its first sound does.
        const early = held.at - r.startedAt < 300 && step > loop / 2;
        const at = placeNote(early ? 0 : step, length, loop, grid);
        r.done.push({ channelId: held.channelId, note: { id: 0, pitch, start_step: at.start, duration_steps: at.length, velocity: held.velocity } });
        window.clearTimeout(r.timer);
        r.timer = window.setTimeout(flush, SETTLE_MS);
      }, () => {});
      r.pending.push(add);
      void add.then(() => (r.pending = r.pending.filter((p) => p !== add)));
    },
    [flush],
  );

  const stop = useCallback(async () => {
    const r = live.current;
    if (!r.on) return;
    r.on = false;
    setOn(false);
    setMinLoop(0);
    for (const pitch of [...r.held.keys()]) noteOff(pitch);
    await Promise.all(r.pending);
    flush();
    void dawBridge.setMinLoop(0);
    // The last notes belong to the same undo step.
    window.setTimeout(() => !live.current.on && setRecordingNotes(false), 50);
    hostRef.current.onSetHint(r.count > 0 ? `Recorded ${r.count} note${r.count === 1 ? "" : "s"}` : "No notes recorded");
  }, [flush, noteOff]);

  const start = useCallback(() => {
    const { project, songMode, recording, isPlaying, setSongMode, onSetHint } = hostRef.current;
    if (!project || project.channels.length === 0) return onSetHint("Add an instrument first");
    if (recording) return onSetHint("Stop recording the microphone first");
    if (songMode) setSongMode(false);
    const steps = Number(getSetting("notes.recordBars")) * 16;
    Object.assign(live.current, { on: true, minLoop: steps, pattern: project.active_pattern, startedAt: isPlaying ? -Infinity : 0, count: 0, done: [] });
    live.current.held.clear();
    void dawBridge.setMinLoop(steps);
    setRecordingNotes(true);
    setMinLoop(steps);
    setOn(true);
    onSetHint(isPlaying ? "Recording notes: play along" : "Recording starts with the first note you play");
  }, []);

  const toggle = useCallback(() => void (live.current.on ? stop() : start()), [start, stop]);

  const noteOn = useCallback(
    (channelId: number, pitch: number, velocity: number, step: number | Promise<number>) => {
      const r = live.current;
      if (!r.on) return;
      if (r.held.has(pitch)) noteOff(pitch);
      const at = performance.now();
      const asked = Promise.resolve(step);
      asked.catch(() => {});
      r.held.set(pitch, { channelId, velocity, step: asked, at });
      if (!hostRef.current.isPlaying && r.startedAt === 0) {
        r.startedAt = at;
        // After the step was read, so that it is where the pattern stood.
        void asked.finally(() => hostRef.current.play()).catch(() => {});
      }
    },
    [noteOff],
  );

  useEffect(
    () =>
      dawBridge.onMidiActivity((e) => {
        if (e.on) noteOn(e.channel_id, e.note, e.velocity / 127, e.step);
        else noteOff(e.note);
      }),
    [noteOn, noteOff],
  );

  // It ends with playback, and when something else than the pattern it began in is played.
  const { isPlaying, songMode, recording, project } = host;
  const pattern = project?.active_pattern;
  const wasPlaying = useRef(isPlaying);
  useEffect(() => {
    const stopped = wasPlaying.current && !isPlaying;
    wasPlaying.current = isPlaying;
    if (stopped || songMode || recording || pattern !== live.current.pattern) void stop();
  }, [isPlaying, songMode, recording, pattern, stop]);

  // A reload of the interface in the middle of it.
  useEffect(() => void dawBridge.setMinLoop(0), []);

  return { on, minLoop, toggle, noteOn, noteOff };
}
