//! Audio engine, sequencer, and project model for Depeche Studio.

pub mod audio;
pub mod model;

pub use audio::{
    AudioChannelInit, AudioEngine, AudioTelemetry, EngineCommand, PluginGarbage, SCOPE_LEN,
};
pub use model::{
    Channel, ChannelPattern, MixerInsert, Pattern, PianoNote, Project, StepCell, MIXER_INSERTS,
};
