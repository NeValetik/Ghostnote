//! Sounds that come with the plugin. A preset lists what differs from the defaults.

use crate::params::{P, P::*, PARAMS, Values};

pub struct Preset {
    pub name: &'static str,
    pub group: &'static str,
    set: &'static [(P, f32)],
}

const SINGLE: f32 = 0.0;
const HUMBUCKER: f32 = 1.0;
const HOLLOW: f32 = 2.0;
const STEEL: f32 = 3.0;
const NYLON: f32 = 4.0;
const TWELVE: f32 = 5.0;
const BASS: f32 = 6.0;

const DIRECT: f32 = 0.0;
const CLEAN: f32 = 1.0;
const CRUNCH: f32 = 2.0;
const LEAD: f32 = 3.0;

const OPEN_CAB: f32 = 1.0;
const CLOSED_CAB: f32 = 2.0;
const BASS_CAB: f32 = 3.0;

pub static PRESETS: [Preset; 21] = [
    Preset { name: "Clean Chime", group: "Electric", set: &[
        (Guitar, SINGLE), (Pickup, 0.5), (Tone, 0.9), (Amp, CLEAN), (Gain, 0.35), (Treble, 0.6), (Presence, 0.6),
        (Cabinet, OPEN_CAB), (Release, 420.0), (Chorus, 0.2), (ReverbMix, 0.22),
    ] },
    Preset { name: "Funk Snap", group: "Electric", set: &[
        (Guitar, SINGLE), (Pickup, 0.3), (Tone, 1.0), (PickPosition, 9.0), (PickHardness, 0.85), (PickNoise, 0.55),
        (Amp, CLEAN), (Gain, 0.25), (Bass, 0.35), (Treble, 0.62), (Compressor, 0.6), (Release, 45.0), (Strum, 5.0),
        (StrumDirection, 2.0), (ReverbMix, 0.08), (ReverbSize, 0.25), (AmpLevel, 1.0),
    ] },
    Preset { name: "Blues Edge", group: "Electric", set: &[
        (Guitar, SINGLE), (Pickup, 1.0), (Tone, 0.75), (PickHardness, 0.6), (Amp, CRUNCH), (Gain, 0.18), (Mid, 0.6),
        (Cabinet, OPEN_CAB), (VibratoDepth, 10.0), (Release, 220.0), (ReverbMix, 0.2), (AmpLevel, -1.5),
    ] },
    Preset { name: "Crunch Rhythm", group: "Electric", set: &[
        (Guitar, HUMBUCKER), (Pickup, 0.1), (Tone, 0.95), (PickHardness, 0.8), (Amp, CRUNCH), (Gain, 0.55), (Mid, 0.6),
        (Cabinet, CLOSED_CAB), (DoubleTrack, 1.0), (Width, 0.85), (Release, 70.0), (Strum, 6.0), (Resonance, 0.0),
        (ReverbMix, 0.07), (ReverbSize, 0.3), (AmpLevel, -2.5),
    ] },
    Preset { name: "Metal Chug", group: "Electric", set: &[
        (Guitar, HUMBUCKER), (Pickup, 0.0), (Tone, 1.0), (PickPosition, 8.0), (PickHardness, 0.95), (PickNoise, 0.5),
        (SoftMute, 1.0), (Amp, LEAD), (Gain, 0.45), (Bass, 0.6), (Mid, 0.42), (Treble, 0.6), (Presence, 0.62),
        (Cabinet, CLOSED_CAB), (DoubleTrack, 1.0), (Width, 1.0), (Release, 40.0), (Strum, 2.0), (Resonance, 0.0),
        (ReverbMix, 0.0), (AmpLevel, 1.0),
    ] },
    Preset { name: "Singing Lead", group: "Electric", set: &[
        (Guitar, HUMBUCKER), (Pickup, 0.85), (Tone, 0.8), (Sustain, 0.85), (Mode, 1.0), (Glide, 35.0),
        (VibratoDepth, 22.0), (VibratoRate, 5.4), (Amp, LEAD), (Gain, 0.6), (Mid, 0.68), (Cabinet, CLOSED_CAB),
        (Release, 120.0), (Resonance, 0.0), (DelayMix, 0.3), (DelayTime, 5.0), (DelayFeedback, 0.35), (ReverbMix, 0.2),
        (ReverbSize, 0.6), (AmpLevel, -3.0),
    ] },
    Preset { name: "Surf Drip", group: "Electric", set: &[
        (Guitar, SINGLE), (Pickup, 0.15), (Tone, 0.95), (PickPosition, 10.0), (Amp, CLEAN), (Gain, 0.45), (Treble, 0.6),
        (Release, 180.0), (VibratoDepth, 8.0), (VibratoRate, 6.0), (ReverbMix, 0.55), (ReverbSize, 0.55), (AmpLevel, 3.0),
    ] },
    Preset { name: "Ambient Swell", group: "Electric", set: &[
        (Guitar, SINGLE), (Pickup, 0.9), (Tone, 0.55), (PickHardness, 0.25), (PickNoise, 0.0), (Sustain, 0.9),
        (Resonance, 0.5), (Release, 2600.0), (Strum, 30.0), (Amp, CLEAN), (Gain, 0.3), (Compressor, 0.5), (Chorus, 0.5),
        (DelayMix, 0.5), (DelayTime, 5.0), (DelayFeedback, 0.6), (ReverbMix, 0.75), (ReverbSize, 0.95),
    ] },
    Preset { name: "Jazz Box", group: "Hollow", set: &[
        (Guitar, HOLLOW), (Pickup, 1.0), (Tone, 0.35), (Body, 0.55), (PickPosition, 24.0), (PickHardness, 0.35),
        (PickNoise, 0.15), (Amp, CLEAN), (Gain, 0.2), (Bass, 0.55), (Mid, 0.6), (Treble, 0.4), (Release, 160.0),
        (Strum, 8.0), (ReverbMix, 0.12), (AmpLevel, 2.0),
    ] },
    Preset { name: "Rockabilly", group: "Hollow", set: &[
        (Guitar, HOLLOW), (Pickup, 0.2), (Tone, 0.9), (Body, 0.5), (PickHardness, 0.7), (Amp, CRUNCH), (Gain, 0.08),
        (Cabinet, OPEN_CAB), (DelayMix, 0.4), (DelayTime, 0.0), (DelayFeedback, 0.12), (Release, 130.0), (ReverbMix, 0.15), (AmpLevel, 2.5),
    ] },
    Preset { name: "Steel Strum", group: "Acoustic", set: &[
        (Guitar, STEEL), (Pickup, 1.0), (Tone, 0.85), (PickPosition, 17.0), (PickHardness, 0.72), (PickNoise, 0.5),
        (Release, 900.0), (Resonance, 0.35), (Strum, 16.0), (StrumDirection, 2.0), (Amp, DIRECT), (Cabinet, 0.0),
        (Width, 1.0), (ReverbMix, 0.14),
    ] },
    Preset { name: "Steel Fingerpicked", group: "Acoustic", set: &[
        (Guitar, STEEL), (Pickup, 0.95), (Tone, 0.7), (PickPosition, 22.0), (PickHardness, 0.42), (PickNoise, 0.15),
        (Release, 1600.0), (Resonance, 0.45), (Strum, 9.0), (Amp, DIRECT), (Cabinet, 0.0), (Compressor, 0.25),
        (Width, 0.9), (ReverbMix, 0.2),
    ] },
    Preset { name: "Doubled Acoustics", group: "Acoustic", set: &[
        (Guitar, STEEL), (Pickup, 0.9), (Tone, 0.9), (Body, 0.4), (PickHardness, 0.78), (PickNoise, 0.6), (Release, 500.0),
        (Resonance, 0.2), (Strum, 14.0), (StrumDirection, 2.0), (Amp, DIRECT), (Cabinet, 0.0), (DoubleTrack, 1.0),
        (Width, 0.95), (ReverbMix, 0.1),
    ] },
    Preset { name: "Stage Acoustic", group: "Acoustic", set: &[
        (Guitar, STEEL), (Pickup, 0.15), (Tone, 0.8), (PickHardness, 0.7), (Release, 450.0), (Strum, 11.0), (Amp, DIRECT),
        (Cabinet, 0.0), (Compressor, 0.4), (ReverbMix, 0.16),
    ] },
    Preset { name: "Nylon Classical", group: "Acoustic", set: &[
        (Guitar, NYLON), (Pickup, 1.0), (Tone, 0.85), (Body, 0.65), (PickPosition, 20.0), (PickHardness, 0.4),
        (PickNoise, 0.12), (Release, 700.0), (Resonance, 0.4), (Strum, 14.0), (Amp, DIRECT), (Cabinet, 0.0), (Width, 0.9),
        (ReverbMix, 0.26), (ReverbSize, 0.5), (AmpLevel, 2.0),
    ] },
    Preset { name: "Bossa Nylon", group: "Acoustic", set: &[
        (Guitar, NYLON), (Pickup, 0.8), (Tone, 0.7), (PickPosition, 30.0), (PickHardness, 0.3), (PickNoise, 0.05),
        (Release, 110.0), (Strum, 3.0), (Amp, DIRECT), (Cabinet, 0.0), (ReverbMix, 0.12), (ReverbSize, 0.3),
    ] },
    Preset { name: "12-string Jangle", group: "Acoustic", set: &[
        (Guitar, TWELVE), (Pickup, 0.9), (Tone, 0.9), (Body, 0.45), (PickHardness, 0.75), (PickNoise, 0.45),
        (Release, 1200.0), (Resonance, 0.25), (Strum, 18.0), (Amp, DIRECT), (Cabinet, 0.0), (Width, 1.0),
        (ReverbMix, 0.18),
    ] },
    Preset { name: "Finger Bass", group: "Bass", set: &[
        (Guitar, BASS), (Pickup, 0.45), (Tone, 0.68), (PickPosition, 16.0), (PickHardness, 0.45), (PickNoise, 0.1),
        (Release, 70.0), (Resonance, 0.0), (Strum, 0.0), (Amp, CLEAN), (Gain, 0.3), (Cabinet, BASS_CAB),
        (Compressor, 0.4), (ReverbMix, 0.0), (AmpLevel, 2.0),
    ] },
    Preset { name: "Picked Bass", group: "Bass", set: &[
        (Guitar, BASS), (Pickup, 0.25), (Tone, 0.9), (PickPosition, 11.0), (PickHardness, 0.85), (PickNoise, 0.5),
        (Release, 55.0), (Resonance, 0.0), (Strum, 0.0), (Amp, CRUNCH), (Gain, 0.12), (Bass, 0.62), (Cabinet, BASS_CAB),
        (Compressor, 0.35), (ReverbMix, 0.0),
    ] },
    Preset { name: "Muted Bass", group: "Bass", set: &[
        (Guitar, BASS), (Pickup, 1.0), (Tone, 0.4), (PalmMute, 0.55), (PickHardness, 0.3), (PickNoise, 0.05),
        (StringAge, 0.7), (Release, 60.0), (Resonance, 0.0), (Strum, 0.0), (Amp, DIRECT), (Cabinet, BASS_CAB),
        (Compressor, 0.35), (ReverbMix, 0.0), (AmpLevel, 3.0),
    ] },
    Preset { name: "Fuzz Bass", group: "Bass", set: &[
        (Guitar, BASS), (Pickup, 0.4), (Tone, 0.8), (PickHardness, 0.75), (Mode, 1.0), (Glide, 20.0), (Release, 60.0),
        (Resonance, 0.0), (Amp, LEAD), (Gain, 0.3), (Bass, 0.7), (Mid, 0.6), (Treble, 0.4), (Cabinet, BASS_CAB),
        (ReverbMix, 0.0),
    ] },
];

impl Preset {
    /// Every parameter's normalized value in this preset. Volume and tuning belong to the song, not
    /// the sound, so they are left out (`None`).
    pub fn values(&self) -> impl Iterator<Item = (usize, Option<f32>)> + '_ {
        PARAMS.iter().enumerate().map(|(i, p)| {
            if [Volume as usize, Tune as usize, Tuning as usize].contains(&i) {
                return (i, None);
            }
            let plain = self.set.iter().find(|(id, _)| *id as usize == i).map_or(p.default, |(_, v)| *v);
            (i, Some(p.normalized(plain)))
        })
    }

    pub fn apply(&self, values: &Values) {
        for (i, v) in self.values() {
            if let Some(v) = v {
                values.set(i, v);
            }
        }
    }

    /// Whether `values` still hold this preset, untouched.
    pub fn matches(&self, values: &Values) -> bool {
        self.values().all(|(i, v)| v.is_none_or(|v| (v - values.get(i)).abs() < 1e-3))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_distinct_and_in_range() {
        for (i, p) in PRESETS.iter().enumerate() {
            for (id, plain) in p.set {
                let param = &PARAMS[*id as usize];
                assert!((param.plain(param.normalized(*plain)) - plain).abs() < 0.01 * plain.abs().max(1.0), "{}: {}", p.name, param.name);
            }
            let values = Values::default();
            p.apply(&values);
            let matching: Vec<_> = PRESETS.iter().enumerate().filter(|(_, q)| q.matches(&values)).map(|(k, _)| k).collect();
            assert_eq!(matching, [i], "{}", p.name);
        }
    }
}
