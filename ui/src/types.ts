export interface StepCell {
  active: boolean;
  velocity: number;
  note: number;
}

export interface PianoNote {
  id: number;
  pitch: number;
  start_step: number;
  duration_steps: number;
  velocity: number;
}

export interface ChannelPattern {
  channel_id: number;
  steps: StepCell[];
  notes: PianoNote[];
}

export interface Pattern {
  name: string;
  num_steps: number;
  tracks: ChannelPattern[];
}

/**
 * Effective playback length of a pattern in 16th-note steps:
 * at least `pattern.num_steps`, rounded up to full bars (multiples of 16)
 * when piano-roll notes extend further.
 */
export function patternLoopSteps(pattern: Pattern | undefined): number {
  const base = Math.max(1, pattern?.num_steps ?? 16);
  if (!pattern) return base;
  let maxEnd = base;
  for (const track of pattern.tracks) {
    for (const note of track.notes) {
      const end = Math.max(0, note.start_step) + Math.max(0.1, note.duration_steps);
      if (end > maxEnd) maxEnd = end;
    }
  }
  // A pattern that isn't whole 4/4 bars long is repeated as it is.
  const unit = base % 16 === 0 ? 16 : base;
  return Math.ceil(maxEnd / unit) * unit;
}

export interface Channel {
  id: number;
  name: string;
  plugin_id: string;
  color: [number, number, number];
  volume: number;
  pan: number;
  muted: boolean;
  solo: boolean;
  param_values: [number, number][];
  /** Mixer insert this channel feeds (1-based); null goes straight to master. */
  mixer_track: number | null;
  /** Audio file played by sampler channels. */
  sample_path?: string | null;
  /** How the sample's length is changed, at the same pitch. Absent: played as it is. */
  stretch?: SampleStretch | null;
  /** Where the sample is cut, in seconds of the file; note 60 plays the first slice. */
  slices?: number[];
  /** The channel with the recording that plays in this one's place while it is frozen. */
  frozen?: number | null;
}

export interface SampleStretch {
  /** In time with the song at any tempo, or always `ratio` times its own length. */
  mode: "follow_tempo" | "fixed";
  /** The recording's own tempo. */
  source_bpm: number;
  ratio: number;
}

/** How many times longer than its file a channel's sample is played. Same as in the engine. */
export function stretchRatio(channel: Channel, bpm: number): number {
  const s = channel.stretch;
  if (!s) return 1;
  return Math.max(0.25, Math.min(4, s.mode === "follow_tempo" ? s.source_bpm / bpm : s.ratio));
}

/** The sampler's parameter ids, as in `sampler.rs`. */
export const SAMPLER_PARAM = {
  start: 5,
  end: 6,
  reverse: 7,
  loop: 8,
  cutoff: 9,
  resonance: 10,
  fadeIn: 11,
  fadeOut: 12,
} as const;

/** Plugin id of the built-in sampler that plays dropped audio files. */
export const SAMPLER_ID = "org.depeche.sampler";
/** Plugin id of the FL-style 7-band Ghostnote Equalizer. */
export const DEPECHE_EQ_ID = "org.depeche.fx.depeche_eq";

export const FX_SLOTS = 8;

export interface EffectSlot {
  plugin_id: string;
  name: string;
  enabled: boolean;
  param_values: [number, number][];
  plugin_path?: string | null;
  /** How much of the effect is heard, 0 to 1. Missing means 1. */
  mix?: number;
  /** The mixer track (1-based) it listens to instead of its own input. */
  sidechain?: number | null;
}

/** A copy of a mixer track, after its fader, that goes into another one. */
export interface InsertSend {
  target: number;
  level: number;
}

export interface MixerInsert {
  volume: number;
  pan: number;
  muted: boolean;
  solo: boolean;
  effects?: (EffectSlot | null)[];
  /** A name of its own, for groups. */
  name?: string | null;
  /** The mixer track (1-based) it goes into. Missing means the master. */
  output?: number | null;
  sends?: InsertSend[];
}

export const MIXER_INSERTS = 16;

export interface Project {
  name: string;
  bpm: number;
  swing: number;
  master_volume: number;
  metronome: boolean;
  channels: Channel[];
  patterns: Pattern[];
  active_pattern: number;
  next_channel_id: number;
  next_note_id: number;
  mixer: MixerInsert[];
  /** Stacked mastering FX slots on the Master bus (0..FX_SLOTS). */
  master_effects?: (EffectSlot | null)[];
  /** The song: patterns placed on the playlist. */
  arrangement: ArrangementClip[];
  /** Muted playlist tracks (0-based). */
  muted_tracks: number[];
  /** Automation curves on the playlist. */
  automation?: AutomationClip[];
  /** Named parts of the song, by start. */
  markers?: SongMarker[];
  /** Where the tempo or the time signature changes, by start. */
  time_changes?: TimeChange[];
  /** What the knobs and faders of a MIDI controller move. */
  midi_controls?: MidiControl[];
}

export interface MidiControl {
  /** 0-119, 128 for aftertouch, 129 for the pitch wheel. */
  controller: number;
  /** MIDI channel, 0-15. */
  channel: number;
  target: AutomationTarget;
}

export interface Signature {
  beats: number;
  /** 2, 4, 8 or 16. */
  unit: number;
}

/** From `bar` on the song has another tempo, another time signature, or both. */
export interface TimeChange {
  id: number;
  /** Like the `bar` of a clip: in whole notes from the start, whatever the signatures. */
  bar: number;
  /** Not at the very start: that is the project's `bpm`. */
  bpm?: number | null;
  signature?: Signature | null;
}

/** Where a named part of the song starts, in bars. It lasts until the next one. */
export interface SongMarker {
  id: number;
  bar: number;
  name: string;
}

/** A pattern on the playlist. `bar` and `length_bars` are fractional when placed freely. */
export interface ArrangementClip {
  id: number;
  track: number;
  bar: number;
  pattern: number;
  length_bars: number;
  muted: boolean;
  /** How far into the sound the clip starts, in bars (cropped from the left). */
  offset_bars?: number;
  /** Fades at the ends of a sound, in bars. */
  fade_in_bars?: number;
  fade_out_bars?: number;
}

/** What an automation clip moves. Inserts are 1-based; `bus` 0 is Master. Mirrors the engine's enum. */
export type AutomationTarget =
  | { kind: "master_volume" }
  | { kind: "channel_volume"; channel: number }
  | { kind: "channel_pan"; channel: number }
  | { kind: "channel_param"; channel: number; param: number }
  | { kind: "insert_volume"; insert: number }
  | { kind: "insert_pan"; insert: number }
  | { kind: "fx_param"; bus: number; slot: number; param: number };

/** `t` is the position along the clip (0..1), `v` the value (0..1) inside the clip's min..max. */
export interface AutomationPoint {
  t: number;
  v: number;
  /** How the curve travels from this point to the next; a straight line when missing. */
  shape?: AutomationShape;
}

export type AutomationShape = "linear" | "step" | "smooth";

export interface AutomationClip {
  id: number;
  track: number;
  bar: number;
  length_bars: number;
  target: AutomationTarget;
  min: number;
  max: number;
  points: AutomationPoint[];
  muted: boolean;
}

export type ExportFormat = "wav" | "mp3" | "stems";

/** What the engine reports when an export finishes. */
export interface ExportDone {
  path: string;
  seconds: number;
  /** Stems: how many files were written. */
  files?: number;
  /** Song: gated programme loudness (LUFS) and highest sample (dBFS). */
  lufs?: number;
  peak_db?: number;
}

export interface ExportOptions {
  format: ExportFormat;
  /** WAV: 16, 24, or 32 (float). */
  bits?: number;
  /** MP3 bitrate in kbps. */
  kbps?: number;
  sample_rate?: number;
}

export interface ParamInfo {
  id: number;
  name: string;
  /** A choice names its values here, separated by bars: "Off|On". See `paramChoices`. */
  unit: string;
  min: number;
  max: number;
  default_value: number;
}

export interface PluginDescriptor {
  id: string;
  name: string;
  vendor: string;
  version: string;
  category: string;
  format: "builtin" | "dspf" | "vst3" | "vst2";
  is_external: boolean;
  loadable: boolean;
  path: string | null;
  params: ParamInfo[];
}

export interface BrowserNode {
  name: string;
  path: string;
  kind: "folder" | "audio";
  extension: string | null;
  children: BrowserNode[];
}

/** Audio outputs the system offers. */
export interface AudioOutputs {
  devices: string[];
  /** The device picked by name; null follows the system default. */
  selected: string | null;
  /** The device audio is going to right now. */
  current: string;
  sample_rate: number;
}

export interface Telemetry {
  playhead_step: number;
  is_playing: boolean;
  /** Playing the arrangement; playhead_step is then a song position. */
  song_mode: boolean;
  peak_left: number;
  peak_right: number;
  sample_rate: number;
  /** The output device in use; changes when Windows switches the default or one is picked. */
  device_name: string;
  scope: number[];
  channel_peaks: [number, number][];
  /** Peaks of mixer inserts 1..MIXER_INSERTS, in order. */
  insert_peaks: number[];
  /** Log-spaced 20 Hz..20 kHz FFT spectrum magnitudes (0..1, -72..0 dB). */
  spectrum?: number[];
  /** Master loudness in LUFS: the last 400 ms, the last 3 s and the whole run. -120 means silence. */
  lufs_momentary?: number;
  lufs_short_term?: number;
  lufs_integrated?: number;
  /** What the recorder is doing. */
  record?: "off" | "count_in" | "recording";
  /** Beats left of the count-in. */
  count_in?: number;
  /** Song position where the recording started, in steps. */
  record_start?: number;
  /** Loudest recent sample of the open microphone; 1 is too loud. */
  input_level?: number;
  /** How far behind effects make what is heard, in milliseconds. */
  latency_ms?: number;
  /** Why the recording can't go on, if it can't. */
  record_problem?: string | null;
  /** How busy the audio thread is; at 1 the sound breaks up. */
  load?: number;
  /** Blocks of sound that came too late since the start. */
  late_blocks?: number;
}

/** A microphone or other input. */
export interface AudioInput {
  name: string;
  channels: number;
  sample_rate: number;
  is_default: boolean;
}

/** Hearing yourself: not at all, as the microphone hears you, or through the track's effects. */
export type MonitorMode = "off" | "direct" | "effects";

export interface InputSettings {
  /** null is the system's default input. */
  device: string | null;
  /** "auto", "1" (one channel) or "1+2" (a stereo pair). */
  source: string;
  gain_db: number;
  monitor: MonitorMode;
  /** The playlist track being recorded, for its effects. */
  track: number;
}

export interface RecordRequest {
  track: number;
  /** Song position in steps; null starts right where the song is playing. */
  from: number | null;
  count_in_bars: number;
  /** Record these many bars over and over, every pass its own take. */
  loop_bars: number | null;
  offset_ms: number;
  /** Local date and time for the file name. */
  stamp: string;
}

export interface Recorded {
  project: Project;
  /** The new clips, the audible one first. Empty if it was stopped during the count-in. */
  clips: ArrangementClip[];
  name: string;
}

/** A ready-made chain of effects for a voice. */
export interface VocalChain {
  id: string;
  name: string;
  about: string;
  /** Names of its effects, in order. */
  effects: string[];
}

export interface InitialState {
  project: Project;
  plugins: PluginDescriptor[];
  discovered_vst: PluginDescriptor[];
  device_name: string;
  sample_rate: number;
  plugins_dir: string;
  sample_trees: BrowserNode[];
}

export interface RescanResult {
  plugins: PluginDescriptor[];
  discovered_vst: PluginDescriptor[];
  message: string;
}

/** One folder searched for plugins. */
export interface PluginFolder {
  path: string;
  /** Searched automatically (Ghostnote's own plugins folder, the system folders); not editable. */
  builtin: boolean;
  exists: boolean;
  /** VST2/VST3 plugins found in it. */
  found: number;
}

export interface PluginFolders {
  folders: PluginFolder[];
  scan: RescanResult;
}

export type WorkspaceView = "studio" | "rack" | "roll";

/** The names a choice parameter's values go by (value 0 is the first), or null for a plain number. */
export const paramChoices = (p: ParamInfo): string[] | null => (p.unit.includes("|") ? p.unit.split("|") : null);
