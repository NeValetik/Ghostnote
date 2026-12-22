//! Audio engine, sequencer, and project model for Ghostnote.

pub mod audio;
mod bus;
pub mod delay;
pub mod freeze;
pub mod guard;
pub mod key;
pub mod loudness;
pub mod midi;
pub mod model;
pub mod record;
pub mod render;
pub mod routing;
pub mod stems;
pub mod stretch;
pub mod takes;
pub mod tempo;

pub use audio::{
    AudioChannelInit, AudioEngine, AudioTelemetry, EngineCommand, PluginGarbage, RecordPhase, RecordRequest,
    SCOPE_LEN, SPECTRUM_BINS, output_device_names,
};
pub use freeze::{finish_frozen, freeze_project, frozen_sampler_params, same_performance};
pub use guard::{Fault, Guarded, PluginHealth};
pub use key::{Key, song_key};
pub use loudness::{LUFS_FLOOR, Loudness, LoudnessMeter, measure as measure_loudness};
pub use record::{InputConfig, InputDevice, InputSource, Monitor, Pass, Take, input_devices};
pub use render::{
    ExportFormat, RenderChannel, RenderFxSlot, RenderedAudio, SongSchedule, render_song,
    render_song_with_fx, write_audio,
};
pub use stems::{StemGroup, conform_length, stem_file_stem, stem_groups, stem_needs, StemNeeds, stem_length_samples, stem_project};
pub use stretch::{SampleStretch, StretchMode};
pub use routing::{Routing, check as check_routing, takes_sidechain};
pub use tempo::{BeatGrid, Signature, TempoMap, TimeChange};
pub use takes::{RECORDING_PREFIX, is_recording, place_passes, recording_insert};
pub use model::{
    ArrangementClip, AutomationClip, AutomationPoint, AutomationShape, AutomationTarget, Channel, ChannelPattern, EffectSlot, InsertSend, MAX_PATTERNS, MidiControl, MixerInsert, Pattern, PianoNote, Project, SongMarker,
    StepCell, FX_SLOTS, MIXER_INSERTS,
};
