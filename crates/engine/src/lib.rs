//! Audio engine, sequencer, and project model for Depeche Studio.

pub mod audio;
pub mod model;
pub mod render;

pub use audio::{
    AudioChannelInit, AudioEngine, AudioTelemetry, EngineCommand, PluginGarbage, SCOPE_LEN,
    output_device_names,
};
pub use render::{ExportFormat, RenderChannel, RenderedAudio, SongSchedule, render_song, write_audio};
pub use model::{
    ArrangementClip, Channel, ChannelPattern, MixerInsert, Pattern, PianoNote, Project, StepCell, MIXER_INSERTS,
};
