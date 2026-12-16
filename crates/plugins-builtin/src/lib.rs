//! Built-in DSPF instrument catalog for Depeche Studio.

pub mod drums;
pub mod sampler;
pub mod sub_synth;

pub use drums::{ClapSynth, HiHatSynth, KickSynth, SnareSynth};
pub use sampler::{SAMPLER_ID, SampleData, SamplerInstance, decode_file, sampler_params};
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

#[cfg(test)]
mod tests {
    use super::*;
    use dspf_api::{DspfEvent, DspfHostInfo};

    #[test]
    fn all_builtins_render_audio_on_note_on() {
        let mut registry = PluginRegistry::new();
        register_builtins(&mut registry);

        let host = DspfHostInfo {
            sample_rate: 44100.0,
            bpm: 120.0,
            is_playing: true,
        };
        let events = [DspfEvent::note_on(0, 60, 0.9)];

        for entry in registry.list() {
            let mut inst = registry
                .instantiate(&entry.metadata.id, 44100.0)
                .expect("instantiate builtin");
            let mut left = vec![0.0_f32; 512];
            let mut right = vec![0.0_f32; 512];
            inst.process(&mut left, &mut right, &events, &host);

            let peak = left
                .iter()
                .chain(right.iter())
                .fold(0.0_f32, |acc, &s| acc.max(s.abs()));
            assert!(
                peak > 0.01,
                "builtin {} produced silence (peak={peak})",
                entry.metadata.id
            );
        }
    }

    #[test]
    fn dynamic_example_plugin_loads_and_renders() {
        // Locate compiled example plugin in target/debug if built.
        let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let workspace_root = manifest_dir.parent().unwrap().parent().unwrap();
        let lib_name = if cfg!(target_os = "windows") {
            "dspf_fm_bell.dll"
        } else if cfg!(target_os = "macos") {
            "libdspf_fm_bell.dylib"
        } else {
            "libdspf_fm_bell.so"
        };
        let plugin_path = workspace_root.join("target").join("debug").join(lib_name);
        if !plugin_path.exists() {
            return;
        }

        let mut registry = PluginRegistry::new();
        let meta = registry
            .load_dynamic(&plugin_path)
            .expect("load dynamic DSPF plugin");
        assert_eq!(meta.id, "org.depeche.example.fm-bell");
        assert_eq!(meta.name, "FM Bell");

        let mut inst = registry
            .instantiate(&meta.id, 44100.0)
            .expect("instantiate dynamic DSPF plugin");
        assert_eq!(inst.params().len(), 4);

        inst.set_param(0, 3.5);
        assert!((inst.get_param(0) - 3.5).abs() < 0.001);

        let host = DspfHostInfo {
            sample_rate: 44100.0,
            bpm: 120.0,
            is_playing: true,
        };
        let events = [DspfEvent::note_on(0, 69, 0.9)];
        let mut left = vec![0.0_f32; 512];
        let mut right = vec![0.0_f32; 512];
        inst.process(&mut left, &mut right, &events, &host);

        let peak = left.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()));
        assert!(peak > 0.01, "dynamic FM Bell plugin produced silence");
    }
}
