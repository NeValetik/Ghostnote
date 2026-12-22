//! Works out the key of a song from its notes, so pitch correction can start in the right one.

use crate::model::{Channel, Project};
use crate::render::SongSchedule;

/// A key: the root as semitones above C, and major or minor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub root: u8,
    pub minor: bool,
}

/// How much each step above the root is used in major and in minor music (Krumhansl).
const MAJOR: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

/// Drums and recordings have notes too, but not ones that say anything about the key.
fn has_pitch(ch: &Channel) -> bool {
    let id = ch.plugin_id.to_lowercase();
    let name = ch.name.to_lowercase();
    !["kick", "snare", "hihat", "clap", "drum", "sampler", "percussion", ".tom", "cymbal"].iter().any(|w| id.contains(w))
        && !["drum", "kick", "snare", "percussion"].iter().any(|w| name.contains(w))
}

/// The key the song is most likely in, or `None` if there are too few notes to tell.
pub fn song_key(project: &Project) -> Option<Key> {
    let project = &project.thawed();
    let song = SongSchedule::build(project);
    let mut weight = [0.0f64; 12];
    let mut add = |note: u8, steps: f64| weight[note as usize % 12] += steps.clamp(0.25, 16.0);
    for ch in project.channels.iter().filter(|c| !c.muted && has_pitch(c)) {
        if let Some(events) = song.events.get(&ch.id) {
            for (i, on) in events.iter().enumerate().filter(|(_, e)| e.on) {
                let off = events[i..].iter().find(|e| !e.on && e.note == on.note);
                add(on.note, off.map_or(1.0, |e| e.step - on.step));
            }
        } else {
            // Nothing on the playlist yet: go by the pattern being worked on.
            let Some(track) = project.active_pattern().track(ch.id) else { continue };
            track.notes.iter().for_each(|n| add(n.pitch, n.duration_steps as f64));
            track.steps.iter().filter(|s| s.active).for_each(|s| add(s.note, 1.0));
        }
    }
    if weight.iter().filter(|w| **w > 0.0).count() < 3 {
        return None;
    }
    let fit = |profile: &[f64; 12], root: usize| {
        let mean = |x: &[f64; 12]| x.iter().sum::<f64>() / 12.0;
        let (mw, mp) = (mean(&weight), mean(profile));
        let (mut top, mut a, mut b) = (0.0, 0.0, 0.0);
        for i in 0..12 {
            let (w, p) = (weight[(root + i) % 12] - mw, profile[i] - mp);
            top += w * p;
            a += w * w;
            b += p * p;
        }
        top / (a * b).sqrt().max(1.0e-12)
    };
    (0..24)
        .map(|k| (Key { root: (k % 12) as u8, minor: k >= 12 }, fit(if k < 12 { &MAJOR } else { &MINOR }, k % 12)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(key, _)| key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PianoNote;

    fn song(notes: &[(u8, f32)]) -> Project {
        let mut p = Project::starter();
        let id = p.channels.iter().find(|c| has_pitch(c)).unwrap().id;
        for ch in &mut p.channels {
            ch.muted = ch.id != id;
        }
        p.arrangement.clear();
        for t in &mut p.patterns[p.active_pattern].tracks {
            t.notes.clear();
            t.steps.iter_mut().for_each(|s| s.active = false);
        }
        let track = p.active_pattern_mut().ensure_track(id);
        let mut at = 0.0;
        for (i, (pitch, steps)) in notes.iter().enumerate() {
            track.notes.push(PianoNote { id: i as u64, pitch: *pitch, start_step: at, duration_steps: *steps, velocity: 0.8 });
            at += steps;
        }
        p
    }

    #[test]
    fn tells_major_from_its_relative_minor() {
        // C F G C, as chords.
        let major = [48, 52, 55, 53, 57, 60, 55, 59, 62, 48, 52, 55, 60].map(|n| (n, 4.0));
        assert_eq!(song_key(&song(&major)), Some(Key { root: 0, minor: false }));
        // Am Dm E Am.
        let minor = [45, 48, 52, 50, 53, 57, 52, 56, 59, 45, 48, 52, 57].map(|n| (n, 4.0));
        assert_eq!(song_key(&song(&minor)), Some(Key { root: 9, minor: true }));
    }

    #[test]
    fn doesnt_guess_from_nothing() {
        assert_eq!(song_key(&song(&[])), None);
        assert_eq!(song_key(&song(&[(48, 4.0), (55, 4.0)])), None);
    }
}
