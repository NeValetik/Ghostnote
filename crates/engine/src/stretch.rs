//! How a sampler channel's recording is fitted to the song: stretched to its tempo, and cut into
//! slices. The stretching itself is done by `plugins_builtin::stretch`.

use serde::{Deserialize, Serialize};

use crate::model::{Channel, PianoNote, Project};

/// Limits of [`Channel::stretch_ratio`].
const RATIOS: (f64, f64) = (0.25, 4.0);
/// The note that plays a sample as it is, and the first slice.
const ROOT: u8 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StretchMode {
    /// As long as it takes to be in time with the song, whatever its tempo.
    FollowTempo,
    /// Always `ratio` times its own length.
    Fixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SampleStretch {
    pub mode: StretchMode,
    /// The recording's own tempo.
    pub source_bpm: f32,
    /// Used by [`StretchMode::Fixed`].
    pub ratio: f32,
}

impl Channel {
    /// How many times longer than its file the channel's sample is played, in a song at `bpm`.
    pub fn stretch_ratio(&self, bpm: f32) -> f64 {
        let ratio = match &self.stretch {
            None => return 1.0,
            Some(s) if s.mode == StretchMode::FollowTempo => s.source_bpm as f64 / bpm.max(1.0) as f64,
            Some(s) => s.ratio as f64,
        };
        if ratio.is_finite() { ratio.clamp(RATIOS.0, RATIOS.1) } else { 1.0 }
    }
}

fn steps(seconds: f64, bpm: f32) -> f64 {
    seconds * bpm as f64 / 60.0 * 4.0
}

fn bars(steps: f64) -> f64 {
    // A loop that is a whole number of bars must not become one longer because of rounding.
    (steps / 16.0 - 1e-3).ceil().max(1.0)
}

/// `(pitch, start, duration)` of every slice, in steps.
fn slice_notes(slices: &[f32], ratio: f64, seconds: f64, bpm: f32) -> Vec<(u8, f32, f32)> {
    let starts: Vec<f64> = slices.iter().map(|s| steps(*s as f64 * ratio, bpm)).collect();
    let end = steps(seconds * ratio, bpm);
    starts
        .iter()
        .enumerate()
        .take((128 - ROOT) as usize)
        .map(|(i, &start)| {
            let stop = starts.get(i + 1).copied().unwrap_or(end);
            (ROOT + i as u8, start as f32, (stop - start).max(0.125) as f32)
        })
        .collect()
}

impl Project {
    /// Sets how a channel's sample is stretched, and keeps what plays it in step: clips of the
    /// whole sound become as long as it is now, and slices written by [`Project::write_slices`]
    /// move with it. `seconds` is the length of the file.
    pub fn set_stretch(&mut self, channel: u32, stretch: Option<SampleStretch>, seconds: f64) {
        let bpm = self.bpm;
        let Some(ch) = self.channels.iter_mut().find(|c| c.id == channel) else { return };
        let before = ch.stretch_ratio(bpm);
        ch.stretch = stretch;
        let after = ch.stretch_ratio(bpm);
        if ch.slices.is_empty() {
            self.fit_clips(channel, seconds * before, seconds * after);
            return;
        }
        let old = slice_notes(&ch.slices, before, seconds, bpm);
        let new = slice_notes(&ch.slices, after, seconds, bpm);
        for track in self.patterns.iter_mut().flat_map(|p| &mut p.tracks).filter(|t| t.channel_id == channel) {
            // Only as they were written: notes somebody has edited are theirs.
            let same = track.notes.len() == old.len()
                && track.notes.iter().zip(&old).all(|(n, o)| n.pitch == o.0 && (n.start_step - o.1).abs() < 0.01);
            if same {
                for (note, n) in track.notes.iter_mut().zip(&new) {
                    (note.start_step, note.duration_steps) = (n.1, n.2);
                }
            }
        }
    }

    /// After a sound's length changed (in seconds): patterns that only play that sound from its
    /// start, and their clips, become as long as the sound is now. Shortened clips stay as long as
    /// they were, and cropped ones still start at the same place in the sound.
    fn fit_clips(&mut self, channel: u32, before: f64, after: f64) {
        let sound = steps(before, self.bpm);
        let now = steps(after, self.bpm).max(2.0);
        for index in 0..self.patterns.len() {
            let pattern = &mut self.patterns[index];
            let mut used = pattern.tracks.iter_mut().filter(|t| !t.notes.is_empty() || t.steps.iter().any(|s| s.active));
            let (Some(track), None) = (used.next(), used.next()) else { continue };
            if track.channel_id != channel || track.steps.iter().any(|s| s.active) {
                continue;
            }
            let [note] = track.notes.as_mut_slice() else { continue };
            if note.start_step != 0.0 || note.pitch != ROOT {
                continue;
            }
            // A note as long as the sound, or off the grid because it was when the tempo was
            // another. Anything else is a note somebody drew.
            let was = note.duration_steps as f64;
            let off_grid = (was * 4.0 - (was * 4.0).round()).abs() > 1e-3;
            if (was - sound).abs() > 0.01 * sound && !off_grid {
                continue;
            }
            note.duration_steps = now as f32;
            pattern.set_num_steps(bars(now) as usize * 16);
            for clip in self.arrangement.iter_mut().filter(|c| c.pattern == index) {
                clip.offset_bars *= now / was.max(1e-6);
                if clip.offset_bars != 0.0 {
                    continue;
                }
                if (clip.length_bars - bars(was)).abs() < 1e-6 {
                    clip.length_bars = bars(now);
                } else if (clip.length_bars - was / 16.0).abs() < 1e-3 {
                    clip.length_bars = now / 16.0;
                }
            }
        }
    }

    /// True when something in the song plays the channel.
    fn is_played(&self, channel: u32) -> bool {
        let tracks = self.patterns.iter().flat_map(|p| &p.tracks);
        tracks.filter(|t| t.channel_id == channel).any(|t| !t.notes.is_empty() || t.steps.iter().any(|s| s.active))
    }

    /// Cuts a channel's sample at `slices` (seconds of the file) and writes one note per slice into
    /// the active pattern, each where its slice is in the recording. A channel that already plays
    /// its whole sample somewhere is left alone, and a copy of it is cut. Returns the cut channel.
    pub fn write_slices(&mut self, channel: u32, slices: Vec<f32>, seconds: f64) -> Option<u32> {
        let index = self.channels.iter().position(|c| c.id == channel)?;
        let id = if self.channels[index].slices.is_empty() && self.is_played(channel) {
            let id = self.alloc_channel_id();
            let mut copy = self.channels[index].clone();
            copy.id = id;
            copy.name = format!("{} slices", copy.name);
            copy.mixer_track = self.free_mixer_track();
            self.channels.push(copy);
            for pattern in &mut self.patterns {
                pattern.ensure_track(id);
            }
            id
        } else {
            channel
        };
        let bpm = self.bpm;
        let ch = self.channels.iter_mut().find(|c| c.id == id)?;
        ch.slices = slices;
        ch.frozen = None;
        let notes = slice_notes(&ch.slices, ch.stretch_ratio(bpm), seconds, bpm);
        let notes = notes
            .into_iter()
            .map(|(pitch, start_step, duration_steps)| PianoNote { id: self.alloc_note_id(), pitch, start_step, duration_steps, velocity: 0.9 })
            .collect();
        let track = self.active_pattern_mut().ensure_track(id);
        track.steps.iter_mut().for_each(|s| s.active = false);
        track.notes = notes;
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ArrangementClip, Pattern};

    /// A song at 120 with a two-bar (4 s) sound on channel 1.
    fn song() -> Project {
        let mut p = Project::starter();
        p.bpm = 120.0;
        let mut pat = Pattern::new("Loop", 32, &[1]);
        pat.ensure_track(1).notes.push(PianoNote { id: 900, pitch: 60, start_step: 0.0, duration_steps: 32.0, velocity: 1.0 });
        p.patterns.push(pat);
        let clip = |id, offset_bars, length_bars| ArrangementClip { id, track: 0, bar: 0.0, pattern: p.patterns.len() - 1, length_bars, muted: false, offset_bars, fade_in_bars: 0.0, fade_out_bars: 0.0 };
        p.arrangement = vec![clip(1, 0.0, 2.0), clip(2, 0.0, 0.5), clip(3, 1.0, 1.0)];
        p
    }

    #[test]
    fn following_the_tempo_keeps_the_sound_as_many_beats_long() {
        let mut p = song();
        p.channels[0].stretch = Some(SampleStretch { mode: StretchMode::FollowTempo, source_bpm: 90.0, ratio: 1.0 });
        let beats = |bpm: f32| 4.0 * p.channels[0].stretch_ratio(bpm) * bpm as f64 / 60.0;
        assert!((beats(120.0) - 6.0).abs() < 1e-9 && (beats(75.0) - 6.0).abs() < 1e-9);
        p.channels[0].stretch = Some(SampleStretch { mode: StretchMode::Fixed, source_bpm: 90.0, ratio: 1.5 });
        assert_eq!((p.channels[0].stretch_ratio(60.0), p.channels[0].stretch_ratio(200.0)), (1.5, 1.5));
        p.channels[0].stretch = None;
        assert_eq!(p.channels[0].stretch_ratio(60.0), 1.0);
    }

    fn follow(source_bpm: f32) -> Option<SampleStretch> {
        Some(SampleStretch { mode: StretchMode::FollowTempo, source_bpm, ratio: 1.0 })
    }

    #[test]
    fn clips_grow_with_their_sound_but_shortened_ones_do_not() {
        let mut p = song();
        // Four seconds are two bars at 120; recorded at 180, they are three.
        p.set_stretch(1, follow(180.0), 4.0);
        let pat = p.patterns.last().unwrap();
        assert_eq!((pat.track(1).unwrap().notes[0].duration_steps, pat.num_steps), (48.0, 48));
        let clips = |p: &Project| p.arrangement.iter().map(|c| (c.offset_bars, c.length_bars)).collect::<Vec<_>>();
        assert_eq!(clips(&p), [(0.0, 3.0), (0.0, 0.5), (1.5, 1.0)]);
        p.set_stretch(1, None, 4.0);
        assert_eq!(clips(&p), [(0.0, 2.0), (0.0, 0.5), (1.0, 1.0)]);
    }

    #[test]
    fn a_note_somebody_drew_keeps_its_length() {
        let mut p = song();
        let pat = p.patterns.last_mut().unwrap();
        pat.ensure_track(1).notes[0].duration_steps = 1.0;
        p.set_stretch(1, follow(180.0), 4.0);
        let pat = p.patterns.last().unwrap();
        assert_eq!((pat.track(1).unwrap().notes[0].duration_steps, pat.num_steps), (1.0, 32));
    }

    #[test]
    fn slices_become_notes_in_time_and_move_with_the_stretch() {
        let mut p = song();
        let count = p.channels.len();
        let id = p.write_slices(1, vec![0.0, 0.5, 1.5], 2.0).unwrap();
        // Channel 1 plays its whole sound in a clip, so a copy was cut.
        assert!(id != 1 && p.channels.len() == count + 1 && p.channels[0].slices.is_empty());
        let notes = |p: &Project| p.active_pattern().track(id).unwrap().notes.iter().map(|n| (n.pitch, n.start_step, n.duration_steps)).collect::<Vec<_>>();
        assert_eq!(notes(&p), [(60, 0.0, 4.0), (61, 4.0, 8.0), (62, 12.0, 4.0)]);
        // Recorded at 60, played at 120: the same beats in half the time.
        p.set_stretch(id, follow(60.0), 2.0);
        assert_eq!(notes(&p), [(60, 0.0, 2.0), (61, 2.0, 4.0), (62, 6.0, 2.0)]);
        // Cutting again replaces the notes and needs no other channel.
        assert_eq!(p.write_slices(id, vec![0.0, 1.0], 2.0), Some(id));
        assert_eq!(notes(&p), [(60, 0.0, 4.0), (61, 4.0, 4.0)]);
    }
}
