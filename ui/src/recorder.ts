import { songGrid } from "./tempo/songTime";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { dawBridge, isTauri } from "./bridge";
import type { ArrangementClip, MonitorMode, Project, Telemetry } from "./types";

/* ================================================================== settings */

export interface RecordSettings {
  /** null is the system's default microphone. */
  device: string | null;
  /** "auto", "1" (one channel) or "1+2" (a stereo pair). */
  source: string;
  gainDb: number;
  countInBars: 0 | 1 | 2;
  monitor: MonitorMode;
  /** Record these many bars over and over, or null to go on until stopped. */
  loopBars: number | null;
  /** Shifts takes earlier (positive) to make up for slow audio hardware. */
  offsetMs: number;
}

const STORAGE_KEY = "ghostnote.recording";
const DEFAULTS: RecordSettings = {
  device: null,
  source: "auto",
  gainDb: 0,
  countInBars: 1,
  monitor: "off",
  loopBars: null,
  offsetMs: 0,
};

function loadSettings(): RecordSettings {
  try {
    // Hearing yourself always starts off: through speakers it can howl.
    return { ...DEFAULTS, ...JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "{}"), monitor: "off" };
  } catch {
    return DEFAULTS;
  }
}

function saveSettings(s: RecordSettings) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(s));
  } catch {
    /* storage unavailable: the settings last until the app closes */
  }
}

/* ================================================================== helpers */

const message = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : String(e));

/** Local date and time as "20261224-183000". */
function stamp(d = new Date()): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
}

/** The first playlist track with nothing on it. */
function firstFreeTrack(p: Project): number {
  const used = new Set([...p.arrangement, ...(p.automation ?? [])].map((c) => c.track));
  let t = 0;
  while (used.has(t)) t++;
  return t;
}

/** Loudness while recording, for the live waveform: one value per 64th note since the start. */
export interface LiveTake {
  startStep: number;
  levels: number[];
}
export const LEVELS_PER_STEP = 4;

/* ================================================================== the recorder */

export type RecordPhase = "off" | "starting" | "count_in" | "recording" | "saving";

export interface FinishedTake {
  name: string;
  /** The audible one first; the rest are earlier passes of a repeated recording. */
  clips: ArrangementClip[];
  fromStep: number;
}

export interface Recorder {
  settings: RecordSettings;
  set: (patch: Partial<RecordSettings>) => void;
  phase: RecordPhase;
  /** Recording or measuring: the transport belongs to the recorder. */
  busy: boolean;
  /** The track the user armed, or null. */
  armed: number | null;
  arm: (track: number | null) => void;
  /** Where the next take goes (or the running one is going). */
  track: number;
  /** The mixer track it goes through, once the microphone is open. */
  insert: number | null;
  /** The microphone in use, or null while it's closed. */
  input: string | null;
  inputError: string | null;
  panelOpen: boolean;
  setPanelOpen: (open: boolean) => void;
  live: React.MutableRefObject<LiveTake>;
  /** The last take, until it is dismissed or another one begins. */
  last: FinishedTake | null;
  dismiss: () => void;
  toggle: () => void;
  stop: () => void;
  redo: () => void;
  discard: () => void;
  measureDelay: () => Promise<void>;
  measuring: boolean;
  onTelemetry: (t: Telemetry) => void;
}

interface RecorderHost {
  project: Project | null;
  setProject: (p: Project) => void;
  telemetryRef: React.MutableRefObject<Telemetry>;
  songMode: boolean;
  setSongMode: (song: boolean) => void;
  /** Brings the playlist into view, where the take appears. */
  showPlaylist: () => void;
  /** A take was placed; `channel` is the one that plays it. */
  onTake: (channel: number) => void;
  onSetHint: (text: string) => void;
}

/** Records the microphone into the playlist: arming, count-in, takes, and what to do with them. */
export function useRecorder(host: RecorderHost): Recorder {
  const hostRef = useRef(host);
  hostRef.current = host;
  const hint = useCallback((text: string) => hostRef.current.onSetHint(text), []);

  const [settings, setSettings] = useState(loadSettings);
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const [phase, setPhaseState] = useState<RecordPhase>("off");
  const phaseRef = useRef<RecordPhase>("off");
  /** The phase right now, also in the middle of something that waits. */
  const phaseNow = (): RecordPhase => phaseRef.current;
  const setPhase = useCallback((p: RecordPhase) => {
    phaseRef.current = p;
    setPhaseState(p);
  }, []);
  const [armed, setArmed] = useState<number | null>(null);
  // Without an armed track, takes keep going to the track of the last one.
  const [lastTrack, setLastTrack] = useState<number | null>(null);
  const [insert, setInsert] = useState<number | null>(null);
  const [input, setInput] = useState<string | null>(null);
  const [inputError, setInputError] = useState<string | null>(null);
  const [panelOpen, setPanelOpen] = useState(false);
  const [measuring, setMeasuring] = useState(false);
  const [last, setLast] = useState<FinishedTake | null>(null);
  const live = useRef<LiveTake>({ startStep: 0, levels: [] });
  const busy = phase !== "off" || measuring;

  const freeTrack = useMemo(() => (host.project ? firstFreeTrack(host.project) : 0), [host.project]);
  const track = armed ?? lastTrack ?? freeTrack;
  const trackRef = useRef(track);
  trackRef.current = track;

  const set = useCallback((patch: Partial<RecordSettings>) => {
    setSettings((s) => {
      const next = { ...s, ...patch };
      saveSettings(next);
      return next;
    });
  }, []);

  /* ---- the microphone: open only while it is needed ---- */

  const inputFor = useCallback(
    (track: number) => {
      const s = settingsRef.current;
      return { device: s.device, source: s.source, gain_db: s.gainDb, monitor: s.monitor, track };
    },
    [],
  );

  // Opening and closing are done one after the other, and only the latest wish counts.
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const openInput = useCallback(
    (track: number) => {
      const job = queue.current.then(async () => {
        const opened = await dawBridge.openAudioInput(inputFor(track));
        setInput(opened.name);
        setInsert(opened.insert);
        setInputError(null);
      });
      queue.current = job.catch(() => {});
      return job;
    },
    [inputFor],
  );

  const wanted = isTauri && (panelOpen || armed !== null || busy);
  const { device, source, gainDb, monitor } = settings;
  useEffect(() => {
    if (!wanted) return;
    // Dragging the volume sends many changes; the last one is enough.
    const timer = window.setTimeout(() => {
      openInput(trackRef.current).catch((e) => {
        setInput(null);
        setInputError(message(e));
      });
    }, 60);
    return () => window.clearTimeout(timer);
  }, [wanted, device, source, gainDb, monitor, track, openInput]);
  useEffect(() => {
    if (!isTauri || !wanted) return;
    return () => {
      queue.current = queue.current.then(() => dawBridge.closeAudioInput()).catch(() => {});
      setInput(null);
    };
  }, [wanted]);

  const arm = useCallback(
    (t: number | null) => {
      if (phaseRef.current !== "off") return;
      setArmed(t);
      setLastTrack(null);
      if (t === null) hint("Not armed · Record uses a free track");
      else if (!isTauri) hint("Recording needs the desktop app");
      else hint(`Track ${t + 1} is ready to record · press Record or Shift+R`);
    },
    [hint],
  );

  /* ---- recording ---- */

  /** Set while the backend winds a take up, so that nothing asks it twice. */
  const stopping = useRef<Promise<void> | null>(null);
  /** Whether the engine has reported this recording yet; before that, "off" is old news. */
  const seen = useRef(false);
  const testing = useRef(false);

  const start = useCallback(
    async (from?: number) => {
      if (phaseRef.current !== "off" || testing.current) return;
      if (!isTauri) return hint("Recording needs the desktop app");
      const { telemetryRef, songMode, setSongMode, showPlaylist } = hostRef.current;
      const s = settingsRef.current;
      const t = telemetryRef.current;
      const track = trackRef.current;
      setPhase("starting");
      setLast(null);
      setLastTrack(track);
      showPlaylist();
      // While the song plays, record from right there. Otherwise from the start of the bar.
      const punchIn = from === undefined && t.is_playing && t.song_mode && s.loopBars === null;
      const grid = songGrid(hostRef.current.project ?? {});
      const step = from ?? (t.song_mode ? grid.floor(t.playhead_step / 16 + 0.001) * 16 : 0);
      if (!songMode) setSongMode(true);
      live.current = { startStep: step, levels: [] };
      seen.current = false;
      try {
        await openInput(track);
        await dawBridge.startRecording({
          track,
          from: punchIn ? null : step,
          count_in_bars: punchIn ? 0 : s.countInBars,
          loop_bars: s.loopBars && s.loopBars * grid.part(step / 16).len,
          offset_ms: s.offsetMs,
          stamp: stamp(),
        });
        if (phaseNow() === "starting") setPhase(punchIn || s.countInBars === 0 ? "recording" : "count_in");
        hint("Recording · Space or Record stops");
      } catch (e) {
        setPhase("off");
        setInputError(message(e));
        hint(message(e));
        setPanelOpen(true);
      }
    },
    [hint, openInput, setPhase],
  );

  const stop = useCallback(
    (because?: string) => {
      if (stopping.current) return stopping.current;
      if (phaseRef.current === "off" || phaseRef.current === "starting") return Promise.resolve();
      setPhase("saving");
      const fromStep = live.current.startStep;
      const job = dawBridge
        .stopRecording()
        .then((res) => {
          hostRef.current.setProject(res.project);
          if (res.clips.length === 0) {
            hint(because ?? "Stopped before the recording began");
            return;
          }
          setLastTrack(res.clips[0].track);
          hostRef.current.onTake(res.project.channels[res.project.channels.length - 1].id);
          setLast({ name: res.name, clips: res.clips, fromStep });
          if (live.current.levels.every((l) => l < 0.0005)) {
            hint(`${res.name} is silent · choose another microphone and press Again`);
            setPanelOpen(true);
            return;
          }
          hint(because ?? `${res.name} is on track ${res.clips[0].track + 1}`);
        })
        .catch((e) => hint(message(e)))
        .finally(() => {
          stopping.current = null;
          setPhase("off");
        });
      stopping.current = job;
      return job;
    },
    [hint, setPhase],
  );

  const toggle = useCallback(() => {
    if (phaseRef.current === "off") void start();
    else void stop();
  }, [start, stop]);

  const discardTake = useCallback(async () => {
    const res = await dawBridge.discardLastTake();
    hostRef.current.setProject(res.project);
    setLast(null);
    return res.file;
  }, []);

  const discard = useCallback(() => {
    discardTake()
      .then((file) => hint(`Take removed · its file is still at ${file}`))
      .catch((e) => hint(message(e)));
  }, [discardTake, hint]);

  const redo = useCallback(() => {
    if (!last || phaseRef.current !== "off") return;
    const from = last.fromStep;
    discardTake()
      .then(() => start(from))
      .catch((e) => hint(message(e)));
  }, [last, discardTake, start, hint]);

  const onTelemetry = useCallback(
    (t: Telemetry) => {
      const phase = phaseRef.current;
      if (phase === "off" || phase === "saving") return;
      if (t.record_problem && phase !== "starting") {
        void stop(t.record_problem);
        return;
      }
      if (t.record === "count_in" || t.record === "recording") {
        seen.current = true;
        if (phase !== t.record) setPhase(t.record);
        if (t.record === "recording") {
          const take = live.current;
          take.startStep = t.record_start ?? take.startStep;
          const at = Math.floor((t.playhead_step - take.startStep) * LEVELS_PER_STEP);
          // A repeated recording draws over the pass before it.
          if (at < take.levels.length - LEVELS_PER_STEP) take.levels.length = 0;
          const level = t.input_level ?? 0;
          while (take.levels.length <= at) take.levels.push(level);
        }
      } else if (seen.current) {
        // Something else ended it, such as opening another project.
        setPhase("off");
      }
    },
    [setPhase, stop],
  );

  /* ---- the timing test ---- */

  const measureDelay = useCallback(async () => {
    if (phaseRef.current !== "off" || testing.current) return;
    testing.current = true;
    setMeasuring(true);
    hint("Listening to the clicks…");
    try {
      // The test itself is made without an offset, so its result replaces the old one.
      await openInput(trackRef.current);
      const ms = Math.round(await dawBridge.measureRecordDelay());
      set({ offsetMs: ms });
      hint(ms === 0 ? "Recordings are already on time" : `Recordings came in ${Math.abs(ms)} ms ${ms > 0 ? "late" : "early"} · corrected`);
    } catch (e) {
      hint(message(e));
    } finally {
      testing.current = false;
      setMeasuring(false);
      // The test turns off hearing yourself; this turns it back on.
      openInput(trackRef.current).catch(() => {});
    }
  }, [hint, openInput, set]);

  return {
    settings,
    set,
    phase,
    busy,
    armed,
    arm,
    track,
    insert,
    input,
    inputError,
    panelOpen,
    setPanelOpen,
    live,
    last,
    dismiss: useCallback(() => setLast(null), []),
    toggle,
    stop: useCallback(() => void stop(), [stop]),
    redo,
    discard,
    measureDelay,
    measuring,
    onTelemetry,
  };
}
