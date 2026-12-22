//! Stems: one audio file per mixer track, so a song can be mixed or remastered elsewhere.
//!
//! Each stem is the song rendered with only that track's instruments heard, through the track's
//! own effects, volume and pan, and on through the groups and sends it feeds. Master effects and the master fader are left out, and every stem
//! has the same length so they line up when dropped into another project.
//!
//! An effect that listens to another track (sidechain) still does: that track is rendered along,
//! unheard. The one exception is a key taken from a track the stem itself goes through, a group
//! for instance. There the key has only the stem's own part in it.

use std::collections::BTreeMap;

use crate::model::{AutomationTarget, Project};
use crate::render::{RenderedAudio, SongSchedule};

/// Seconds kept after the song for reverb and release tails; longer tails are cut.
pub const STEM_TAIL_SECONDS: f32 = 4.0;

/// One stem: the instruments that feed one mixer track, or the ones that go straight to master.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StemGroup {
    /// The mixer track (1-based), `None` for instruments routed straight to master.
    pub insert: Option<u32>,
    /// What the file is called: the instrument, "Kick +2", or "Master (direct)".
    pub name: String,
    pub channel_ids: Vec<u32>,
}

/// The stems a project produces. Muted and solo settings are respected, and instruments that
/// never play in the arrangement make no stem.
pub fn stem_groups(project: &Project) -> Vec<StemGroup> {
    let schedule = SongSchedule::build(project);
    let any_solo = project.channels.iter().any(|c| c.solo);
    let heard = crate::routing::heard(project);
    let insert_audible = |track: u32| heard[track as usize - 1];

    let mut by_insert: BTreeMap<Option<u32>, Vec<&crate::model::Channel>> = BTreeMap::new();
    for ch in &project.channels {
        let audible = if any_solo { ch.solo } else { !ch.muted };
        let plays = schedule.events.get(&ch.id).is_some_and(|e| !e.is_empty());
        if !audible || !plays {
            continue;
        }
        if let Some(track) = ch.mixer_track.filter(|t| (1..=crate::model::MIXER_INSERTS as u32).contains(t)) {
            if !insert_audible(track) {
                continue;
            }
            by_insert.entry(Some(track)).or_default().push(ch);
        } else {
            by_insert.entry(None).or_default().push(ch);
        }
    }

    by_insert
        .into_iter()
        .map(|(insert, channels)| {
            let name = match insert {
                None => "Master (direct)".to_string(),
                Some(_) if channels.len() == 1 => channels[0].name.clone(),
                Some(_) => format!("{} +{}", channels[0].name, channels.len() - 1),
            };
            StemGroup { insert, name, channel_ids: channels.iter().map(|c| c.id).collect() }
        })
        .collect()
}

/// What has to be loaded to render a stem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StemNeeds {
    /// Its instruments, and those that are only a sidechain key.
    pub channel_ids: Vec<u32>,
    /// The mixer tracks (1-based) whose effects it takes.
    pub inserts: Vec<usize>,
}

pub fn stem_needs(project: &Project, group: &StemGroup) -> StemNeeds {
    let mut needs = StemNeeds { channel_ids: group.channel_ids.clone(), inserts: Vec::new() };
    if let Some(track) = group.insert {
        let reach = crate::routing::reach(project, track as usize - 1);
        let is_key = |c: &&crate::model::Channel| c.mixer_track.is_some_and(|t| reach.keys.contains(&(t as usize - 1)));
        needs.channel_ids.extend(project.channels.iter().filter(is_key).map(|c| c.id));
        needs.inserts = reach.heard.iter().chain(&reach.keys).map(|b| b + 1).collect();
    }
    needs
}

/// A copy of the project in which only `group` is heard and the master bus is left alone. Mutes
/// and solos of mixer tracks stay, since they decide which way the group is heard.
pub fn stem_project(project: &Project, group: &StemGroup) -> Project {
    let mut p = project.clone();
    let any_solo = p.channels.iter().any(|c| c.solo);
    let keys = group.insert.map_or(Vec::new(), |t| crate::routing::reach(project, t as usize - 1).keys);
    for ch in &mut p.channels {
        let is_key = ch.mixer_track.is_some_and(|t| keys.contains(&(t as usize).wrapping_sub(1)));
        let audible = if any_solo { ch.solo } else { !ch.muted };
        ch.muted = !(group.channel_ids.contains(&ch.id) || (is_key && audible));
        ch.solo = false;
    }
    for &b in &keys {
        crate::routing::keep_for_keys(&mut p.mixer[b], &keys);
    }
    p.master_volume = 1.0;
    p.automation.retain(|a| a.target != AutomationTarget::MasterVolume);
    p
}

/// How many samples every stem has: the song plus a fixed tail.
pub fn stem_length_samples(project: &Project, sample_rate: u32) -> usize {
    let steps = crate::render::song_length_steps(project);
    let bpm = project.bpm.clamp(40.0, 260.0) as f64;
    let steps_per_sample = (bpm / 60.0) * 4.0 / sample_rate as f64;
    (steps / steps_per_sample).ceil() as usize + (STEM_TAIL_SECONDS * sample_rate as f32) as usize
}

/// Pads with silence or trims (with a short fade) so the audio is exactly `samples` long.
pub fn conform_length(audio: &mut RenderedAudio, samples: usize) {
    let fade = (audio.sample_rate as usize / 50).max(1);
    for ch in [&mut audio.left, &mut audio.right] {
        if ch.len() > samples {
            ch.truncate(samples);
            let n = ch.len().min(fade);
            let len = ch.len();
            for i in 0..n {
                ch[len - 1 - i] *= i as f32 / n as f32;
            }
        } else {
            ch.resize(samples, 0.0);
        }
    }
}

/// A file-system-safe, ordered name: `03 Rhythm Gtr L +1`.
pub fn stem_file_stem(index: usize, group: &StemGroup) -> String {
    let clean: String = group
        .name
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c })
        .collect();
    format!("{:02} {}", index + 1, clean.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ArrangementClip, Project};

    fn song() -> Project {
        let mut p = Project::starter();
        p.arrangement = vec![ArrangementClip { id: 1, track: 0, bar: 0.0, pattern: 0, length_bars: 2.0, muted: false, offset_bars: 0.0, fade_in_bars: 0.0, fade_out_bars: 0.0 }];
        p
    }

    #[test]
    fn instruments_on_one_track_share_a_stem_and_the_rest_get_their_own() {
        let mut p = song();
        // Starter channels play in pattern 0; route the first two to track 3 and the third straight to master.
        let ids: Vec<u32> = p.channels.iter().map(|c| c.id).collect();
        p.channels[0].mixer_track = Some(3);
        p.channels[1].mixer_track = Some(3);
        p.channels[2].mixer_track = None;
        let groups = stem_groups(&p);
        let shared = groups.iter().find(|g| g.insert == Some(3)).expect("track 3 stem");
        assert_eq!(shared.channel_ids, vec![ids[0], ids[1]]);
        assert!(shared.name.ends_with("+1"), "{}", shared.name);
        let direct = groups.iter().find(|g| g.insert.is_none()).expect("direct stem");
        assert_eq!(direct.name, "Master (direct)");
        assert!(direct.channel_ids.contains(&ids[2]));
        // Groups are ordered by track, direct (None) first.
        let order: Vec<_> = groups.iter().map(|g| g.insert).collect();
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(order, sorted);
    }

    #[test]
    fn muted_and_silent_instruments_make_no_stem() {
        let mut p = song();
        let silent = p.channels.last().unwrap().id;
        // Take the last channel out of every pattern so it never plays.
        for pat in &mut p.patterns {
            pat.tracks.retain(|t| t.channel_id != silent);
        }
        let muted = p.channels[0].id;
        p.channels[0].muted = true;
        let ids: Vec<u32> = stem_groups(&p).iter().flat_map(|g| g.channel_ids.clone()).collect();
        assert!(!ids.contains(&silent), "never plays");
        assert!(!ids.contains(&muted), "muted");
        assert!(!ids.is_empty());
    }

    #[test]
    fn a_stem_project_hears_only_its_group_and_skips_the_master_fader() {
        let mut p = song();
        p.master_volume = 0.4;
        p.channels.iter_mut().for_each(|c| c.solo = false);
        let groups = stem_groups(&p);
        let g = &groups[0];
        let sp = stem_project(&p, g);
        for ch in &sp.channels {
            assert_eq!(ch.muted, !g.channel_ids.contains(&ch.id), "channel {}", ch.id);
        }
        assert_eq!(sp.master_volume, 1.0);
    }

    #[test]
    fn conform_pads_and_trims_to_the_same_length() {
        let mut short = RenderedAudio { left: vec![0.5; 100], right: vec![0.5; 100], sample_rate: 48_000 };
        conform_length(&mut short, 300);
        assert_eq!((short.left.len(), short.right.len()), (300, 300));
        assert_eq!(short.left[299], 0.0);
        let mut long = RenderedAudio { left: vec![0.5; 5_000], right: vec![0.5; 5_000], sample_rate: 48_000 };
        conform_length(&mut long, 2_000);
        assert_eq!(long.left.len(), 2_000);
        assert_eq!(long.left[1_999], 0.0, "ends faded");
        assert_eq!(long.left[0], 0.5);
    }

    #[test]
    fn file_names_are_ordered_and_safe() {
        let g = StemGroup { insert: Some(1), name: "Lead: \"Sine\"/1".into(), channel_ids: vec![1] };
        assert_eq!(stem_file_stem(2, &g), "03 Lead_ _Sine__1");
    }

    #[test]
    fn stem_length_is_the_song_plus_the_tail() {
        let p = song();
        let sr = 48_000;
        let len = stem_length_samples(&p, sr);
        let bar = (60.0 / p.bpm as f64 * 4.0 * sr as f64) as usize;
        assert!(len >= 2 * bar + (STEM_TAIL_SECONDS * sr as f32) as usize - 2);
        assert!(len <= 2 * bar + (STEM_TAIL_SECONDS * sr as f32) as usize + 2);
    }
}
