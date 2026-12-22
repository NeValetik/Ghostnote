//! Audio engine, sequencer, and project model for Ghostnote.

pub mod audio;
pub mod delay;
pub mod key;
pub mod loudness;
pub mod midi;
pub mod model;
pub mod record;
pub mod render;
pub mod stems;
pub mod takes;

pub use audio::{
    AudioChannelInit, AudioEngine, AudioTelemetry, EngineCommand, PluginGarbage, RecordPhase, RecordRequest,
    SCOPE_LEN, SPECTRUM_BINS, output_device_names,
};
pub use key::{Key, song_key};
pub use loudness::{LUFS_FLOOR, Loudness, LoudnessMeter, measure as measure_loudness};
pub use record::{InputConfig, InputDevice, InputSource, Monitor, Pass, Take, input_devices};
pub use render::{
    ExportFormat, RenderChannel, RenderFxSlot, RenderedAudio, SongSchedule, render_song,
    render_song_with_fx, write_audio,
};
pub use stems::{StemGroup, conform_length, stem_file_stem, stem_groups, stem_length_samples, stem_project};
pub use takes::{RECORDING_PREFIX, is_recording, place_passes, recording_insert};
pub use model::{
    ArrangementClip, AutomationClip, AutomationPoint, AutomationShape, AutomationTarget, Channel, ChannelPattern, EffectSlot, MixerInsert, Pattern, PianoNote, Project,
    StepCell, FX_SLOTS, MIXER_INSERTS,
};
