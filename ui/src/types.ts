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
}

/** Plugin id of the built-in sampler that plays dropped audio files. */
export const SAMPLER_ID = "org.depeche.sampler";

export interface MixerInsert {
  volume: number;
  pan: number;
  muted: boolean;
  solo: boolean;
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
}

export interface ParamInfo {
  id: number;
  name: string;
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

export interface Telemetry {
  playhead_step: number;
  is_playing: boolean;
  peak_left: number;
  peak_right: number;
  sample_rate: number;
  scope: number[];
  channel_peaks: [number, number][];
  /** Peaks of mixer inserts 1..MIXER_INSERTS, in order. */
  insert_peaks: number[];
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

export type WorkspaceView = "studio" | "rack" | "roll";
