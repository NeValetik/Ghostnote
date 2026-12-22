//! Freezing: an instrument is replaced by a recording of itself, so that it costs next to nothing
//! to play. The recording is a channel of its own, which stands in for the instrument in the mixer
//! and on the playlist, until the instrument is unfrozen.

use crate::model::{ArrangementClip, AutomationTarget, Channel, Pattern, PianoNote, Project};
use crate::render::{RenderedAudio, SongSchedule, song_length_steps};
use crate::stretch::{SampleStretch, StretchMode};
use crate::takes::free_track;

/// The song is rendered this quiet, to stay far from the limiter at the end of the master.
const HEADROOM: f32 = 0.05;

/// The song with only this instrument in it, before its fader, pan, mixer track and the master.
/// Its own knobs still move as they are automated. One that is frozen already plays itself again.
pub fn freeze_project(project: &Project, channel: u32) -> Project {
    let mut p = project.clone();
    p.unfreeze(channel);
    for ch in &mut p.channels {
        (ch.muted, ch.solo) = (ch.id != channel, false);
        if ch.id == channel {
            (ch.volume, ch.pan, ch.mixer_track) = (1.0, 0.0, None);
        }
    }
    p.automation.retain(|a| matches!(a.target, AutomationTarget::ChannelParam { channel: c, .. } if c == channel));
    p.master_volume = HEADROOM;
    p
}

/// Makes what was rendered from [`freeze_project`] as long as that song, and as loud as fits in a
/// file. Returns how many dB it has to be turned up to be at its real level.
pub fn finish_frozen(audio: &mut RenderedAudio, project: &Project) -> f32 {
    // A fader in the middle takes 3 dB off each side.
    let real = std::f32::consts::SQRT_2 / HEADROOM;
    let peak = audio.left.iter().chain(&audio.right).fold(0.0f32, |m, s| m.max(s.abs())) * real;
    let over = peak.max(1.0);
    let gain = real / over;
    audio.left.iter_mut().chain(audio.right.iter_mut()).for_each(|s| *s *= gain);
    let seconds = project.tempo_map().secs(song_length_steps(project));
    crate::stems::conform_length(audio, (seconds * audio.sample_rate as f64 - 1e-6).ceil() as usize);
    20.0 * over.log10()
}

/// The settings a sampler plays a frozen recording with: as it is, from the first sample, turned
/// up by what [`finish_frozen`] said.
pub fn frozen_sampler_params(defaults: impl IntoIterator<Item = (u32, String, f32)>, gain_db: f32) -> Vec<(u32, f32)> {
    let value = |name: &str, default| match name {
        "Gain" => gain_db.min(12.0),
        "Attack" => 0.0,
        _ => default,
    };
    defaults.into_iter().map(|(id, name, default)| (id, value(&name, default))).collect()
}

/// Whether a recording of the instrument made from `then` is still right for `now`.
pub fn same_performance(then: &Project, now: &Project, channel: u32) -> bool {
    let of = |p: &Project| {
        let p = &freeze_project(p, channel);
        let song = SongSchedule::build(p);
        let ch = p.channels.iter().find(|c| c.id == channel)?;
        let source = (ch.plugin_id.clone(), ch.sample_path.clone(), ch.slices.clone(), ch.param_values.clone(), ch.stretch);
        let knobs: Vec<_> = p.automation.iter().filter(|a| matches!(a.target, AutomationTarget::ChannelParam { channel: c, .. } if c == channel)).cloned().collect();
        Some((song.events.get(&channel).cloned(), song.length_steps, song.tempo, source, knobs))
    };
    of(then).is_some() && of(then) == of(now)
}

fn move_automation(p: &mut Project, from: u32, to: u32) {
    let targets = p.automation.iter_mut().map(|a| &mut a.target).chain(p.midi_controls.iter_mut().map(|m| &mut m.target));
    for target in targets {
        match target {
            AutomationTarget::ChannelVolume { channel } | AutomationTarget::ChannelPan { channel } if *channel == from => *channel = to,
            _ => {}
        }
    }
}

impl Project {
    /// Whether a recording plays in place of this instrument.
    pub fn is_frozen(&self, channel: &Channel) -> bool {
        channel.frozen.is_some_and(|by| self.channels.iter().any(|c| c.id == by))
    }

    /// The instrument a recording stands in for.
    pub fn frozen_behind(&self, recording: u32) -> Option<u32> {
        self.channels.iter().find(|c| c.frozen == Some(recording)).map(|c| c.id)
    }

    /// The project with every instrument playing itself: for what needs notes rather than sound.
    pub fn thawed(&self) -> Project {
        let mut p = self.clone();
        for ch in &self.channels {
            p.unfreeze(ch.id);
        }
        p
    }

    /// Puts the recording at `path` in the instrument's place. `params` are the sampler's settings.
    /// Returns the new channel.
    pub fn freeze(&mut self, channel: u32, path: String, params: Vec<(u32, f32)>) -> Option<u32> {
        let at = self.channels.iter().position(|c| c.id == channel)?;
        let steps = song_length_steps(self);
        if self.is_frozen(&self.channels[at]) || steps <= 0.0 {
            return None;
        }
        let one_tempo = self.tempo_map().is_constant();
        let id = self.alloc_channel_id();
        let source = &mut self.channels[at];
        source.frozen = Some(id);
        let name = format!("{} (frozen)", source.name);
        let recording = Channel {
            id,
            name: name.clone(),
            plugin_id: "org.depeche.sampler".into(),
            param_values: params,
            sample_path: Some(path),
            // Another tempo later doesn't put it out of time. If it has several in it already, it
            // can only be played as it is: see `Project::set_tempo`.
            stretch: one_tempo.then_some(SampleStretch { mode: StretchMode::FollowTempo, source_bpm: self.bpm, ratio: 1.0 }),
            slices: Vec::new(),
            frozen: None,
            plugin_path: None,
            ..source.clone()
        };
        source.solo = false;
        self.channels.insert(at + 1, recording);
        move_automation(self, channel, id);

        for pat in &mut self.patterns {
            pat.ensure_track(id);
        }
        let ids: Vec<u32> = self.channels.iter().map(|c| c.id).collect();
        let mut pattern = Pattern::new(name, 16, &ids);
        let note = PianoNote { id: self.alloc_note_id(), pitch: 60, start_step: 0.0, duration_steps: steps as f32, velocity: 1.0 };
        pattern.ensure_track(id).notes.push(note);
        self.patterns.push(pattern);
        let length_bars = steps / 16.0;
        let clip = ArrangementClip {
            id: self.arrangement.iter().map(|c| c.id).max().unwrap_or(0) + 1,
            track: (0..).map(|t| free_track(self, t, 0.0, length_bars)).find(|t| !self.muted_tracks.contains(t))?,
            bar: 0.0,
            pattern: self.patterns.len() - 1,
            length_bars,
            muted: false,
            offset_bars: 0.0,
            fade_in_bars: 0.0,
            fade_out_bars: 0.0,
        };
        self.arrangement.push(clip);
        Some(id)
    }

    /// Brings the instrument back, with the fader, pan and mixer track its recording has now.
    /// Returns the recording's channel, which is gone.
    pub fn unfreeze(&mut self, channel: u32) -> Option<u32> {
        let at = self.channels.iter().position(|c| c.id == channel)?;
        let by = self.channels[at].frozen.take()?;
        let recording = self.channels.iter().position(|c| c.id == by).map(|i| self.channels.remove(i))?;
        let at = self.channels.iter().position(|c| c.id == channel)?;
        let ch = &mut self.channels[at];
        (ch.volume, ch.pan, ch.muted, ch.solo, ch.mixer_track) = (recording.volume, recording.pan, recording.muted, recording.solo, recording.mixer_track);
        move_automation(self, by, channel);
        let plays = |p: &Pattern| p.track(by).is_some_and(|t| !t.notes.is_empty());
        // Only patterns with nothing else in them: something may have been added since.
        while let Some(i) = self.patterns.iter().position(|p| plays(p) && p.tracks.iter().all(|t| t.channel_id == by || (t.notes.is_empty() && t.steps.iter().all(|s| !s.active)))) {
            if self.delete_pattern(i).is_none() {
                break;
            }
        }
        for pat in &mut self.patterns {
            pat.tracks.retain(|t| t.channel_id != by);
        }
        Some(by)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{RenderChannel, render_song};
    use dspf_host::PluginRegistry;
    use plugins_builtin::{SAMPLER_ID, SampleData, SamplerInstance, decode_file, sampler_params};

    const SR: f32 = 44_100.0;

    /// The starter beat over two bars, with the first instrument off-centre and swung.
    fn song() -> Project {
        let mut p = Project::starter();
        p.swing = 0.2;
        p.channels[0].pan = -0.4;
        p.channels[0].volume = 0.7;
        p.arrangement = vec![ArrangementClip { id: 1, track: 0, bar: 0.0, pattern: 0, length_bars: 2.0, muted: false, offset_bars: 0.0, fade_in_bars: 0.0, fade_out_bars: 0.0 }];
        p
    }

    fn render(p: &Project) -> RenderedAudio {
        let mut registry = PluginRegistry::new();
        plugins_builtin::register_builtins(&mut registry);
        let mut channels: Vec<RenderChannel> = p
            .channels
            .iter()
            .map(|ch| {
                let mut plugin: Box<dyn dspf_host::PluginInstance> = match &ch.sample_path {
                    Some(path) => {
                        let data: SampleData = decode_file(std::path::Path::new(path)).unwrap();
                        Box::new(SamplerInstance::new(plugins_builtin::Sound::from(data), SR))
                    }
                    None => registry.instantiate(&ch.plugin_id, SR).unwrap(),
                };
                ch.param_values.iter().for_each(|(id, v)| plugin.set_param(*id, *v));
                RenderChannel { channel_id: ch.id, plugin }
            })
            .collect();
        render_song(p, &mut channels, SR, |_| true).unwrap()
    }

    fn frozen(p: &Project, id: u32, dir: &std::path::Path) -> (Project, u32) {
        let mut audio = render(&freeze_project(p, id));
        let gain = finish_frozen(&mut audio, p);
        let path = dir.join("frozen.wav");
        crate::render::write_wav(&path, &audio, 24).unwrap();
        let mut out = p.clone();
        let by = out.freeze(id, path.to_string_lossy().into_owned(), frozen_sampler_params(sampler_params().into_iter().map(|p| (p.id, p.name, p.default_value)), gain)).unwrap();
        (out, by)
    }

    #[test]
    fn a_frozen_song_sounds_the_same() {
        let dir = std::env::temp_dir().join(format!("ghostnote-freeze-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = song();
        let id = p.channels[0].id;
        let (f, by) = frozen(&p, id, &dir);
        assert_eq!(SongSchedule::build(&f).events.get(&id), None, "the instrument itself rests");
        assert_eq!(f.channels[1].id, by);
        assert_eq!(f.channels[1].plugin_id, SAMPLER_ID);
        assert_eq!(SongSchedule::build(&f).length_steps, 32.0);
        let (a, b) = (render(&p), render(&f));
        let end = (4.0 * 60.0 / p.bpm * 2.0 * SR) as usize - 1_000;
        let far = (0..end).map(|i| (a.left[i] - b.left[i]).abs().max((a.right[i] - b.right[i]).abs())).fold(0.0, f32::max);
        assert!(a.left[..end].iter().any(|s| s.abs() > 0.1));
        assert!(far < 1.0e-3, "off by {far}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_frozen_song_with_several_tempos_sounds_the_same_until_they_change() {
        let dir = std::env::temp_dir().join(format!("ghostnote-freeze-tempo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut p = song();
        let at = |bar, bpm| crate::tempo::TimeChange { id: 1, bar, bpm: Some(bpm), signature: None };
        p.time_changes = vec![at(0.5, 90.0), at(1.25, 170.0)];
        let id = p.channels[0].id;
        let (mut f, by) = frozen(&p, id, &dir);
        let (a, b) = (render(&p), render(&f));
        let end = (p.tempo_map().secs(32.0) * SR as f64) as usize - 1_000;
        let far = (0..end).map(|i| (a.left[i] - b.left[i]).abs().max((a.right[i] - b.right[i]).abs())).fold(0.0, f32::max);
        assert!(far < 1.0e-3, "off by {far}");
        std::fs::remove_dir_all(dir).unwrap();

        let changes = f.time_changes.clone();
        assert!(!f.set_tempo(f.bpm, changes.clone()), "nothing is different");
        assert!(f.set_tempo(f.bpm + 5.0, changes), "it can't be stretched to this");
        assert!(!f.channels.iter().any(|c| c.id == by || c.frozen.is_some()));

        // Made at one tempo, it follows any others.
        let mut q = song();
        q.freeze(id, "x.wav".into(), vec![]).unwrap();
        assert!(!q.set_tempo(90.0, vec![at(1.0, 60.0)]));
        assert!(q.is_frozen(&q.channels[0]));
    }

    #[test]
    fn unfreezing_brings_everything_back() {
        let mut p = song();
        let id = p.channels[0].id;
        p.automation = vec![crate::model::AutomationClip {
            id: 1, track: 1, bar: 0.0, length_bars: 1.0, target: AutomationTarget::ChannelVolume { channel: id }, min: 0.0, max: 1.5, points: vec![], muted: false,
        }];
        let before = serde_json::to_value(&p).unwrap();
        let mut f = p.clone();
        let by = f.freeze(id, "x.wav".into(), vec![]).unwrap();
        assert!(f.is_frozen(&f.channels[0]) && f.frozen_behind(by) == Some(id));
        assert_eq!(f.freeze(id, "x.wav".into(), vec![]), None, "only once");
        assert_eq!(f.automation[0].target, AutomationTarget::ChannelVolume { channel: by });
        assert_ne!(f.arrangement[1].track, 0);
        assert_eq!(f.unfreeze(id), Some(by));
        let mut after = f.clone();
        (after.next_channel_id, after.next_note_id) = (p.next_channel_id, p.next_note_id);
        assert_eq!(serde_json::to_value(&after).unwrap(), before);

        // The mix that was changed meanwhile stays.
        let by = f.freeze(id, "x.wav".into(), vec![]).unwrap();
        f.channels.iter_mut().find(|c| c.id == by).unwrap().volume = 0.3;
        f.unfreeze(id);
        assert_eq!(f.channels[0].volume, 0.3);
    }

    #[test]
    fn a_change_while_freezing_is_noticed() {
        let p = song();
        let id = p.channels[0].id;
        let mut q = p.clone();
        q.channels[0].volume = 0.1;
        assert!(same_performance(&p, &q, id), "the fader isn't recorded");
        q.bpm += 1.0;
        assert!(!same_performance(&p, &q, id));
        let mut q = p.clone();
        q.channels[0].set_param_value(0, 77.0);
        assert!(!same_performance(&p, &q, id));
        q.channels.remove(0);
        assert!(!same_performance(&p, &q, id));
    }

    #[test]
    fn an_instrument_wakes_up_when_its_recording_is_gone() {
        let mut p = song();
        let id = p.channels[0].id;
        let by = p.freeze(id, "x.wav".into(), vec![]).unwrap();
        p.channels.retain(|c| c.id != by);
        assert!(SongSchedule::build(&p).events.contains_key(&id));
        p.normalize();
        assert_eq!(p.channels[0].frozen, None);
    }
}
