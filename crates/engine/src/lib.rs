//! Audio engine, sequencer, and project model for Depeche Studio.

pub mod audio;
pub mod model;

pub use audio::{AudioChannelInit, AudioEngine, AudioTelemetry, EngineCommand, SCOPE_LEN};
pub use model::{Channel, ChannelPattern, Pattern, PianoNote, Project, StepCell};
