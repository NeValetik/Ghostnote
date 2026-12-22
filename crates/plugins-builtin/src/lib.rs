//! Built-in DSPF instrument catalog for Ghostnote.

pub mod drums;
pub mod effects;
pub mod equalizer;
pub mod percussion;
pub mod pluck;
pub mod sampler;
pub mod stretch;
pub mod sub_synth;
pub mod vocal;
pub mod wave_synth;

pub use drums::{ClapSynth, HiHatSynth, KickSynth, SnareSynth};
pub use effects::{
    ChorusFx, CompressorFx, DelayFx, Eq3Fx, LimiterFx, MasterToneFx, ReverbFx, SOFT_CLIP_ID,
    SaturatorFx, SoftClipFx, soft_clip_curve,
};
pub use equalizer::{DEPECHE_EQ_ID, DepecheEqualizer};
pub use percussion::{CYMBAL_ID, CymbalSynth, PERCUSSION_ID, PercussionSynth, TOM_ID, TomSynth};
pub use pluck::{PLUCK_ID, PluckSynth};
pub use sampler::{SAMPLER_ID, SampleData, SamplerInstance, Sound, SoundSlot, decode_file, sampler_params};
pub use sub_synth::SubSynth;
pub use vocal::{
    DEESSER_ID, DOUBLER_ID, DeEsserFx, DoublerFx, GATE_ID, GateFx, HARMONY_ID, HarmonyFx, STRIP_ID, TUNE_ID, TuneFx,
    VOCAL_CHAINS, VocalChain, VocalStripFx,
};
pub use wave_synth::{SAW, SINE, SQUARE, TRIANGLE, WaveSynth};

use dspf_host::PluginRegistry;

/// Register all built-in Ghostnote instruments and effects into a `PluginRegistry`.
pub fn register_builtins(registry: &mut PluginRegistry) {
    registry.register_builtin::<KickSynth>();
    registry.register_builtin::<SnareSynth>();
    registry.register_builtin::<HiHatSynth>();
    registry.register_builtin::<ClapSynth>();
    registry.register_builtin::<TomSynth>();
    registry.register_builtin::<CymbalSynth>();
    registry.register_builtin::<PercussionSynth>();
    registry.register_builtin::<SubSynth>();
    registry.register_builtin::<PluckSynth>();
    registry.register_builtin::<WaveSynth<SINE>>();
    registry.register_builtin::<WaveSynth<TRIANGLE>>();
    registry.register_builtin::<WaveSynth<SQUARE>>();
    registry.register_builtin::<WaveSynth<SAW>>();

    // Mixing & mastering effects
    registry.register_builtin::<DepecheEqualizer>();
    registry.register_builtin::<Eq3Fx>();
    registry.register_builtin::<CompressorFx>();
    registry.register_builtin::<ReverbFx>();
    registry.register_builtin::<DelayFx>();
    registry.register_builtin::<SaturatorFx>();
    registry.register_builtin::<SoftClipFx>();
    registry.register_builtin::<ChorusFx>();
    registry.register_builtin::<LimiterFx>();
    registry.register_builtin::<MasterToneFx>();

    // Voice
    registry.register_builtin::<TuneFx>();
    registry.register_builtin::<HarmonyFx>();
    registry.register_builtin::<DoublerFx>();
    registry.register_builtin::<VocalStripFx>();
    registry.register_builtin::<DeEsserFx>();
    registry.register_builtin::<GateFx>();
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
            if entry.metadata.category == dspf_api::DspfCategory::Effect {
                continue;
            }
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
    fn all_builtin_effects_process_stereo_signal() {
        let mut registry = PluginRegistry::new();
        register_builtins(&mut registry);

        let sr = 44100.0_f32;
        let host = DspfHostInfo {
            sample_rate: sr,
            bpm: 120.0,
            is_playing: true,
        };
        let mut count = 0usize;
        for entry in registry.list() {
            if entry.metadata.category != dspf_api::DspfCategory::Effect {
                continue;
            }
            count += 1;
            let mut inst = registry
                .instantiate(&entry.metadata.id, sr)
                .expect("instantiate builtin effect");
            let mut left: Vec<f32> = (0..8192)
                .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / sr).sin() * 0.5)
                .collect();
            let mut right = left.clone();
            inst.process(&mut left, &mut right, &[], &host);

            let peak = left
                .iter()
                .chain(right.iter())
                .fold(0.0_f32, |acc, &s| {
                    assert!(s.is_finite(), "effect {} produced non-finite sample", entry.metadata.id);
                    acc.max(s.abs())
                });
            assert!(
                peak > 0.05,
                "builtin effect {} produced silence (peak={peak})",
                entry.metadata.id
            );
        }
        assert_eq!(count, 16, "expected 16 built-in effects");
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
