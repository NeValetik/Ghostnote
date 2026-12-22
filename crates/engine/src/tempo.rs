//! Tempo and time-signature changes inside a song.
//!
//! Positions are always counted in steps (sixteenths) from the start of the song, whatever the
//! tempo and the signature. A [`TempoMap`] turns them into seconds and back; a [`BeatGrid`] says
//! where the beats and bars are.

use serde::{Deserialize, Serialize};

use crate::model::Project;
use crate::render::STEPS_PER_BAR;
use crate::stretch::StretchMode;

pub const MIN_BPM: f32 = 40.0;
pub const MAX_BPM: f32 = 260.0;
/// How many tempos a sample that follows the song is stretched to. In a song with more of them it
/// plays the nearest one.
const MAX_TEMPOS: usize = 16;
/// More changes than this are not a song but a mistake.
const MAX_CHANGES: usize = 1_000;

/// `beats` beats of a `unit`-th note in a bar, like 3/4 or 6/8.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    pub beats: u8,
    pub unit: u8,
}

impl Default for Signature {
    fn default() -> Self {
        Self { beats: 4, unit: 4 }
    }
}

impl Signature {
    pub fn is_valid(self) -> bool {
        (1..=32).contains(&self.beats) && matches!(self.unit, 2 | 4 | 8 | 16)
    }

    pub fn beat_steps(self) -> f64 {
        STEPS_PER_BAR as f64 / self.unit as f64
    }

    pub fn bar_steps(self) -> f64 {
        self.beat_steps() * self.beats as f64
    }
}

/// From here on the song has another tempo, another time signature, or both.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimeChange {
    pub id: u32,
    /// From the song start, in whole notes (16 steps), like the clips on the playlist.
    pub bar: f64,
    /// Never set at the very start: that is the project's own tempo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<Signature>,
}

/// In order, one at a place, without values that mean nothing.
pub fn clean_changes(changes: &mut Vec<TimeChange>) {
    for c in changes.iter_mut() {
        c.bpm = c.bpm.filter(|b| b.is_finite() && c.bar > 0.0).map(|b| b.clamp(MIN_BPM, MAX_BPM));
        c.signature = c.signature.filter(|s| s.is_valid());
    }
    changes.retain(|c| c.bar.is_finite() && c.bar >= 0.0 && (c.bpm.is_some() || c.signature.is_some()));
    changes.sort_by(|a, b| a.bar.total_cmp(&b.bar));
    changes.dedup_by(|later, first| {
        let same = later.bar == first.bar;
        if same {
            first.bpm = later.bpm.or(first.bpm);
            first.signature = later.signature.or(first.signature);
        }
        same
    });
    changes.truncate(MAX_CHANGES);
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Stretch {
    step: f64,
    secs: f64,
    bpm: f32,
}

impl Stretch {
    fn secs_per_step(&self) -> f64 {
        15.0 / self.bpm as f64
    }
}

/// Where in time every step of the song is. Never empty; the first stretch starts at 0 and also
/// goes for what is before it.
#[derive(Debug, Clone, PartialEq)]
pub struct TempoMap(Vec<Stretch>);

impl Default for TempoMap {
    fn default() -> Self {
        Self::constant(120.0)
    }
}

impl TempoMap {
    pub fn constant(bpm: f32) -> Self {
        Self(vec![Stretch { step: 0.0, secs: 0.0, bpm: bpm.clamp(MIN_BPM, MAX_BPM) }])
    }

    pub fn new(project: &Project) -> Self {
        let mut map = Self::constant(project.bpm);
        let mut changes = project.time_changes.clone();
        clean_changes(&mut changes);
        for c in changes {
            let Some(bpm) = c.bpm else { continue };
            let step = c.bar * STEPS_PER_BAR as f64;
            if bpm != map.bpm_at(step) {
                let secs = map.secs(step);
                map.0.push(Stretch { step, secs, bpm });
            }
        }
        map
    }

    pub fn is_constant(&self) -> bool {
        self.0.len() == 1
    }

    fn at(&self, step: f64) -> &Stretch {
        &self.0[self.0.partition_point(|s| s.step <= step).max(1) - 1]
    }

    /// Seconds from the start of the song to `step`.
    pub fn secs(&self, step: f64) -> f64 {
        let s = self.at(step);
        s.secs + (step - s.step) * s.secs_per_step()
    }

    pub fn step(&self, secs: f64) -> f64 {
        let s = &self.0[self.0.partition_point(|s| s.secs <= secs).max(1) - 1];
        s.step + (secs - s.secs) / s.secs_per_step()
    }

    pub fn between(&self, from: f64, to: f64) -> f64 {
        self.secs(to) - self.secs(from)
    }

    pub fn bpm_at(&self, step: f64) -> f32 {
        self.at(step).bpm
    }

    /// The stretches of the same tempo between two steps.
    pub fn split(&self, from: f64, to: f64) -> Vec<(f64, f64)> {
        let inside = self.0.iter().map(|s| s.step).filter(|s| *s > from + 1e-6 && *s < to - 1e-6);
        let mut cuts: Vec<f64> = std::iter::once(from).chain(inside).collect();
        cuts.push(to);
        cuts.windows(2).map(|w| (w[0], w[1])).collect()
    }

    /// Every tempo in the song that a sample is stretched to, the first one first.
    pub fn tempos(&self) -> Vec<f32> {
        let first = self.0[0].bpm;
        let mut others: Vec<f32> = self.0.iter().map(|s| s.bpm).filter(|b| *b != first).collect();
        others.sort_by(f32::total_cmp);
        others.dedup();
        let most = MAX_TEMPOS - 1;
        if others.len() > most {
            others = (0..most).map(|i| others[i * (others.len() - 1) / (most - 1)]).collect();
        }
        std::iter::once(first).chain(others).collect()
    }
}

/// The one of `tempos` that is nearest to `bpm`.
pub fn nearest(tempos: &[f32], bpm: f32) -> Option<f32> {
    tempos.iter().copied().min_by(|a, b| (a - bpm).abs().total_cmp(&(b - bpm).abs()))
}

/// Where the beats and bars are.
#[derive(Debug, Clone, PartialEq)]
pub struct BeatGrid(Vec<(f64, Signature)>);

impl Default for BeatGrid {
    fn default() -> Self {
        Self(vec![(0.0, Signature::default())])
    }
}

impl BeatGrid {
    pub fn new(project: &Project) -> Self {
        let mut grid = Self::default();
        let mut changes = project.time_changes.clone();
        clean_changes(&mut changes);
        for c in changes {
            let Some(signature) = c.signature else { continue };
            if c.bar == 0.0 {
                grid.0.clear();
            }
            grid.0.push((c.bar * STEPS_PER_BAR as f64, signature));
        }
        grid
    }

    pub fn signature_at(&self, step: f64) -> Signature {
        self.0[self.0.partition_point(|s| s.0 <= step).max(1) - 1].1
    }

    /// The first beat at or after `step`, and whether a bar starts there.
    pub fn next_beat(&self, step: f64) -> (f64, bool) {
        let i = self.0.partition_point(|s| s.0 <= step).max(1) - 1;
        let (start, signature) = self.0[i];
        let n = ((step - start) / signature.beat_steps()).ceil().max(0.0);
        let beat = start + n * signature.beat_steps();
        match self.0.get(i + 1) {
            // A change starts a new bar, even in the middle of one.
            Some((next, _)) if beat >= *next => (*next, true),
            _ => (beat, n as u64 % signature.beats as u64 == 0),
        }
    }
}

impl Project {
    pub fn tempo_map(&self) -> TempoMap {
        TempoMap::new(self)
    }

    /// Sets the tempo at the start of the song and everything that changes on the way. Recordings
    /// of frozen instruments that were made at tempos that are gone now can't be right any more,
    /// so those instruments play themselves again. Returns whether there were any.
    pub fn set_tempo(&mut self, bpm: f32, mut changes: Vec<TimeChange>) -> bool {
        let before = self.tempo_map();
        clean_changes(&mut changes);
        self.bpm = bpm.clamp(MIN_BPM, MAX_BPM);
        self.time_changes = changes;
        if self.tempo_map() == before {
            return false;
        }
        // One made at a single tempo is stretched to any other instead.
        let follows = |id: u32| {
            self.channels.iter().any(|c| c.id == id && c.stretch.is_some_and(|s| s.mode == StretchMode::FollowTempo))
        };
        let stuck: Vec<u32> = self.channels.iter().filter(|c| c.frozen.is_some_and(|by| !follows(by)) && self.is_frozen(c)).map(|c| c.id).collect();
        for id in &stuck {
            self.unfreeze(*id);
        }
        !stuck.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn change(bar: f64, bpm: Option<f32>, signature: Option<(u8, u8)>) -> TimeChange {
        TimeChange { id: bar as u32 + 1, bar, bpm, signature: signature.map(|(beats, unit)| Signature { beats, unit }) }
    }

    fn project(changes: Vec<TimeChange>) -> Project {
        let mut p = Project::blank();
        p.time_changes = changes;
        p
    }

    #[test]
    fn steps_become_seconds_and_back_across_changes() {
        // 120 BPM: 2 s a bar. 60 BPM from bar 3: 4 s. 240 from bar 4: 1 s.
        let map = project(vec![change(3.0, Some(240.0), None), change(2.0, Some(60.0), None)]).tempo_map();
        for (step, secs) in [(-16.0, -2.0), (0.0, 0.0), (16.0, 2.0), (32.0, 4.0), (40.0, 6.0), (48.0, 8.0), (64.0, 9.0)] {
            assert!((map.secs(step) - secs).abs() < 1e-9, "step {step}: {}", map.secs(step));
            assert!((map.step(secs) - step).abs() < 1e-9, "{secs} s: {}", map.step(secs));
        }
        assert_eq!([31.9, 32.0, 48.0].map(|s| map.bpm_at(s)), [120.0, 60.0, 240.0]);
        assert_eq!(map.split(16.0, 56.0), [(16.0, 32.0), (32.0, 48.0), (48.0, 56.0)]);
        assert_eq!(map.split(32.0, 48.0), [(32.0, 48.0)]);
        assert_eq!(map.tempos(), [120.0, 60.0, 240.0]);
    }

    #[test]
    fn changes_that_change_nothing_leave_one_tempo() {
        assert!(project(vec![change(2.0, Some(120.0), Some((3, 4))), change(0.0, Some(90.0), None)]).tempo_map().is_constant());
    }

    #[test]
    fn a_song_full_of_tempos_needs_only_some_versions_of_a_sample() {
        let p = project((1..200).map(|i| change(i as f64, Some(60.0 + i as f32 * 0.5), None)).collect());
        let tempos = p.tempo_map().tempos();
        assert_eq!((tempos.len(), tempos[0]), (MAX_TEMPOS, 120.0));
        assert!((nearest(&tempos, 100.0).unwrap() - 100.0).abs() < 5.0);
    }

    #[test]
    fn changes_are_put_in_order_and_one_at_a_place() {
        let mut list = vec![
            change(4.0, Some(900.0), None),
            change(4.0, None, Some((3, 4))),
            change(1.0, None, Some((3, 5))),
            change(-1.0, Some(100.0), None),
            change(0.0, Some(100.0), Some((6, 8))),
        ];
        clean_changes(&mut list);
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].bar, list[0].bpm, list[0].signature), (0.0, None, Some(Signature { beats: 6, unit: 8 })));
        assert_eq!((list[1].bpm, list[1].signature), (Some(260.0), Some(Signature { beats: 3, unit: 4 })));
    }

    #[test]
    fn beats_and_bars_follow_the_signature() {
        let grid = BeatGrid::new(&project(vec![change(1.0, None, Some((3, 4))), change(2.5, None, Some((6, 8)))]));
        let mut beats = Vec::new();
        let mut at = 0.0;
        while at < 52.0 {
            let (beat, bar) = grid.next_beat(at);
            beats.push((beat, bar));
            at = beat + 0.01;
        }
        let bars: Vec<f64> = beats.iter().filter(|b| b.1).map(|b| b.0).collect();
        assert_eq!(bars, [0.0, 16.0, 28.0, 40.0, 52.0]);
        assert_eq!(beats.iter().filter(|b| b.0 < 40.0).count(), 10, "quarters");
        assert_eq!(beats.iter().filter(|b| b.0 >= 40.0 && b.0 < 52.0).count(), 6, "eighths");
    }
}
