//! Built-in DSPF instrument catalog for Depeche Studio.

pub mod drums;
pub mod sub_synth;

pub use drums::{ClapSynth, HiHatSynth, KickSynth, SnareSynth};
pub use sub_synth::SubSynth;

use dspf_host::PluginRegistry;

/// Register all built-in Depeche Studio instruments into a `PluginRegistry`.
pub fn register_builtins(registry: &mut PluginRegistry) {
    registry.register_builtin::<KickSynth>();
    registry.register_builtin::<SnareSynth>();
    registry.register_builtin::<HiHatSynth>();
    registry.register_builtin::<ClapSynth>();
    registry.register_builtin::<SubSynth>();
}
