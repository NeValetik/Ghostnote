//! Puts recordings on the playlist without ever throwing an older one away.

use std::path::Path;

use crate::model::{ArrangementClip, Project};
use crate::record::Pass;
use crate::render::{STEPS_PER_BAR, audio_track};

/// Files made by the recorder start with this. It is how a recording is told from other sounds.
pub const RECORDING_PREFIX: &str = "rec-";

/// Pieces shorter than this (in bars) aren't worth a clip of their own.
const SLIVER: f64 = 1.0 / 64.0;

/// Whether a pattern is a recording placed as a sound.
pub fn is_recording(project: &Project, pattern: usize) -> bool {
    let Some(track) = project.patterns.get(pattern).and_then(|p| audio_track(project, p)) else { return false };
    project
        .channels
        .iter()
        .find(|c| c.id == track.channel_id)
        .and_then(|c| c.sample_path.as_deref())
        .and_then(|p| Path::new(p).file_name())
        .is_some_and(|n| n.to_string_lossy().starts_with(RECORDING_PREFIX))
}

/// The mixer track that recordings on a playlist track go through, so that they all get the same
/// effects.
pub fn recording_insert(project: &Project, track: u32) -> Option<u32> {
    let clip = project.arrangement.iter().rev().find(|c| c.track == track && is_recording(project, c.pattern))?;
    let id = audio_track(project, &project.patterns[clip.pattern])?.channel_id;
    project.channels.iter().find(|c| c.id == id)?.mixer_track
}

fn end(c: &ArrangementClip) -> f64 {
    c.bar + c.length_bars
}

/// The first track from `from` on with nothing between two bars.
pub(crate) fn free_track(project: &Project, from: u32, start: f64, stop: f64) -> u32 {
    let taken = |track: u32| {
        project.arrangement.iter().any(|c| c.track == track && c.bar < stop - 1.0e-6 && end(c) > start + 1.0e-6)
            || project.automation.iter().any(|c| c.track == track && c.bar < stop && c.bar + c.length_bars > start)
    };
    (from..).find(|t| !taken(*t)).unwrap_or(from)
}

/// Places the passes of a take on `track`: the last one to be heard, the ones before it muted on
/// free tracks below. Where the new take lies over an older recording, that part of the old one
/// moves down and is muted; the rest of it stays. Anything else on the track is left alone, and
/// the take goes to the next free track instead. Returns the new clips, the audible one first.
pub fn place_passes(project: &mut Project, track: u32, pattern: usize, passes: &[Pass]) -> Vec<ArrangementClip> {
    let bars = |steps: f64| steps / STEPS_PER_BAR as f64;
    let mut next_id = project.arrangement.iter().map(|c| c.id).max().unwrap_or(0) + 1;
    let mut id = || {
        next_id += 1;
        next_id - 1
    };
    let Some((last, earlier)) = passes.split_last() else { return Vec::new() };
    let mut clip = |p: &Pass| ArrangementClip {
        id: id(),
        track,
        bar: bars(p.step),
        pattern,
        length_bars: bars(p.length_steps),
        muted: false,
        offset_bars: bars(p.offset_steps),
        fade_in_bars: 0.0,
        fade_out_bars: 0.0,
    };
    let mut keeper = clip(last);
    let mut others: Vec<ArrangementClip> = earlier.iter().map(&mut clip).collect();
    let (start, stop) = (keeper.bar, end(&keeper));

    let over = |c: &ArrangementClip| c.track == track && c.bar < stop - 1.0e-6 && end(c) > start + 1.0e-6;
    let blocked = project.arrangement.iter().any(|c| over(c) && !is_recording(project, c.pattern))
        || project.automation.iter().any(|c| c.track == track && c.bar < stop && c.bar + c.length_bars > start);
    if blocked {
        keeper.track = free_track(project, track + 1, start, stop);
    } else {
        // Cut the older recordings where the new one begins and ends.
        let mut kept = Vec::new();
        let mut replaced = Vec::new();
        for c in std::mem::take(&mut project.arrangement) {
            if !over(&c) {
                kept.push(c);
                continue;
            }
            let part = |from: f64, to: f64, id: u32| ArrangementClip {
                id,
                bar: from,
                length_bars: to - from,
                offset_bars: c.offset_bars + (from - c.bar),
                // Fades stay at the ends they were made for.
                fade_in_bars: if from > c.bar { 0.0 } else { c.fade_in_bars.min(to - from) },
                fade_out_bars: if to < end(&c) { 0.0 } else { c.fade_out_bars.min(to - from) },
                ..c.clone()
            };
            let from = if start - c.bar > SLIVER { start } else { c.bar };
            let to = if end(&c) - stop > SLIVER { stop } else { end(&c) };
            if from > c.bar {
                kept.push(part(c.bar, from, id()));
            }
            if to < end(&c) {
                kept.push(part(to, end(&c), id()));
            }
            replaced.push(part(from, to, c.id));
        }
        project.arrangement = kept;
        for mut old in replaced {
            old.muted = true;
            old.track = free_track(project, track + 1, old.bar, end(&old));
            project.arrangement.push(old);
        }
    }

    project.arrangement.push(keeper.clone());
    let mut placed = vec![keeper.clone()];
    // The latest one on top, right below the one that is heard.
    others.reverse();
    for mut c in others {
        c.muted = true;
        c.track = free_track(project, keeper.track + 1, c.bar, end(&c));
        project.arrangement.push(c.clone());
        placed.push(c);
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Channel, Pattern, PianoNote};

    /// A project with a recording (pattern 1), another recording (2) and a beat (0).
    fn project() -> Project {
        let mut p = Project::starter();
        p.arrangement.clear();
        p.automation.clear();
        p.patterns.truncate(1);
        for name in ["rec-1.wav", "rec-2.wav"] {
            let id = p.alloc_channel_id();
            let mut ch: Channel = p.channels[0].clone();
            (ch.id, ch.plugin_id, ch.sample_path) = (id, "org.depeche.sampler".into(), Some(format!("C:/x/{name}")));
            ch.mixer_track = Some(id + 5);
            p.channels.push(ch);
            let mut pat = Pattern::new(name, 16, &[id]);
            pat.ensure_track(id).notes.push(PianoNote { id: 1, pitch: 60, start_step: 0.0, duration_steps: 640.0, velocity: 0.9 });
            p.patterns.push(pat);
        }
        p
    }

    fn pass(bar: f64, bars: f64, offset: f64) -> Pass {
        Pass { step: bar * 16.0, length_steps: bars * 16.0, offset_steps: offset * 16.0 }
    }

    fn on(p: &Project, track: u32) -> Vec<(f64, f64, f64, usize, bool)> {
        let mut v: Vec<_> = p
            .arrangement
            .iter()
            .filter(|c| c.track == track)
            .map(|c| (c.bar, c.length_bars, c.offset_bars, c.pattern, c.muted))
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v
    }

    #[test]
    fn singing_one_line_again_keeps_the_rest_of_the_old_take() {
        let mut p = project();
        place_passes(&mut p, 2, 1, &[pass(0.0, 16.0, 1.0)]);
        place_passes(&mut p, 2, 2, &[pass(4.0, 2.0, 1.0)]);
        assert_eq!(
            on(&p, 2),
            vec![(0.0, 4.0, 1.0, 1, false), (4.0, 2.0, 1.0, 2, false), (6.0, 10.0, 7.0, 1, false)]
        );
        // The replaced line is still there, muted, in the same place in time.
        assert_eq!(on(&p, 3), vec![(4.0, 2.0, 5.0, 1, true)]);
        assert_eq!(recording_insert(&p, 2), p.channels.last().unwrap().mixer_track);
        let mut ids: Vec<u32> = p.arrangement.iter().map(|c| c.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), p.arrangement.len());
    }

    #[test]
    fn earlier_passes_wait_below_muted() {
        let mut p = project();
        let placed = place_passes(&mut p, 0, 1, &[pass(4.0, 4.0, 1.0), pass(4.0, 4.0, 5.0), pass(4.0, 4.0, 9.0)]);
        assert_eq!(on(&p, 0), vec![(4.0, 4.0, 9.0, 1, false)]);
        assert_eq!(on(&p, 1), vec![(4.0, 4.0, 5.0, 1, true)]);
        assert_eq!(on(&p, 2), vec![(4.0, 4.0, 1.0, 1, true)]);
        assert!(!placed[0].muted && placed.len() == 3);
    }

    #[test]
    fn other_clips_are_never_touched() {
        let mut p = project();
        let beat = ArrangementClip { id: 1, track: 0, bar: 0.0, pattern: 0, length_bars: 8.0, muted: false, offset_bars: 0.0, fade_in_bars: 0.0, fade_out_bars: 0.0 };
        p.arrangement.push(beat.clone());
        let placed = place_passes(&mut p, 0, 1, &[pass(2.0, 2.0, 1.0)]);
        assert_eq!(placed[0].track, 1);
        assert_eq!(p.arrangement[0], beat);
    }

    #[test]
    fn a_take_over_the_whole_old_one_leaves_no_crumbs() {
        let mut p = project();
        place_passes(&mut p, 0, 1, &[pass(4.0, 4.0, 1.0)]);
        place_passes(&mut p, 0, 2, &[pass(4.001, 4.2, 1.0)]);
        assert_eq!(on(&p, 0).len(), 1);
        assert_eq!(on(&p, 1), vec![(4.0, 4.0, 1.0, 1, true)]);
    }
}
