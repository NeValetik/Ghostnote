//! Serializable DAW project, channel, pattern, step sequencer, and piano roll models.

use serde::{Deserialize, Serialize};

/// A single step button in the Channel Rack step sequencer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepCell {
    pub active: bool,
    pub velocity: f32,
    pub note: u8,
}

impl Default for StepCell {
    fn default() -> Self {
        Self {
            active: false,
            velocity: 0.85,
            note: 60, // C4
        }
    }
}

/// A note placed in the Piano Roll.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PianoNote {
    pub id: u64,
    /// MIDI pitch 0..=127 (C4 = 60).
    pub pitch: u8,
    /// Start position in 16th-note steps (0.0 .. pattern.steps).
    pub start_step: f32,
    /// Duration in 16th-note steps.
    pub duration_steps: f32,
    /// Normalized velocity 0.05..=1.0.
    pub velocity: f32,
}

/// Sequence data for one channel within a pattern.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelPattern {
    pub channel_id: u32,
    pub steps: Vec<StepCell>,
    pub notes: Vec<PianoNote>,
}

impl ChannelPattern {
    pub fn new(channel_id: u32, num_steps: usize) -> Self {
        Self {
            channel_id,
            steps: vec![StepCell::default(); num_steps],
            notes: Vec::new(),
        }
    }

    pub fn resize_steps(&mut self, num_steps: usize) {
        self.steps.resize(num_steps, StepCell::default());
    }
}

/// A named pattern containing step & piano roll data for all channels.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pattern {
    pub name: String,
    /// Number of 16th-note steps in the loop (typically 16 or 32).
    pub num_steps: usize,
    pub tracks: Vec<ChannelPattern>,
}

impl Pattern {
    pub fn new(name: impl Into<String>, num_steps: usize, channel_ids: &[u32]) -> Self {
        let tracks = channel_ids
            .iter()
            .map(|&id| ChannelPattern::new(id, num_steps))
            .collect();
        Self {
            name: name.into(),
            num_steps,
            tracks,
        }
    }

    pub fn track(&self, channel_id: u32) -> Option<&ChannelPattern> {
        self.tracks.iter().find(|t| t.channel_id == channel_id)
    }

    pub fn track_mut(&mut self, channel_id: u32) -> Option<&mut ChannelPattern> {
        self.tracks.iter_mut().find(|t| t.channel_id == channel_id)
    }

    pub fn ensure_track(&mut self, channel_id: u32) -> &mut ChannelPattern {
        if let Some(pos) = self.tracks.iter().position(|t| t.channel_id == channel_id) {
            return &mut self.tracks[pos];
        }
        self.tracks
            .push(ChannelPattern::new(channel_id, self.num_steps));
        self.tracks.last_mut().unwrap()
    }

    pub fn set_num_steps(&mut self, num_steps: usize) {
        self.num_steps = num_steps.clamp(4, 64);
        for track in &mut self.tracks {
            track.resize_steps(self.num_steps);
        }
    }

    /// Effective playback length in 16th-note steps: at least `num_steps`,
    /// extended to full bars (multiples of 16) when piano-roll notes reach further. A pattern of
    /// another length, such as one in 3/4, is repeated whole instead.
    pub fn effective_len_steps(&self) -> usize {
        let base = self.num_steps.max(1);
        let mut max_end = base as f32;
        for track in &self.tracks {
            for note in &track.notes {
                let end = note.start_step.max(0.0) + note.duration_steps.max(0.1);
                if end > max_end {
                    max_end = end;
                }
            }
        }
        if max_end > base as f32 {
            let unit = if base % 16 == 0 { 16 } else { base };
            (max_end / unit as f32).ceil() as usize * unit
        } else {
            base
        }
    }
}

/// Number of mixer insert tracks (numbered 1..=MIXER_INSERTS).
pub const MIXER_INSERTS: usize = 16;

/// Number of stacked effect slots on each mixer insert and on Master.
pub const FX_SLOTS: usize = 8;

fn default_true() -> bool {
    true
}

fn full_mix() -> f32 {
    1.0
}

/// One loaded effect in a mixer insert or master FX slot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EffectSlot {
    pub plugin_id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub param_values: Vec<(u32, f32)>,
    /// File path for external VST2/VST3 effects so saved projects reopen cleanly.
    #[serde(default)]
    pub plugin_path: Option<String>,
    /// How much of the effect is heard, 0 (the signal untouched) to 1 (the effect alone). Works
    /// the same for every effect, built in or VST, like the mix knob on a slot in FL Studio.
    #[serde(default = "full_mix")]
    pub mix: f32,
    /// The mixer insert (1-based) this effect listens to instead of its own input, for effects
    /// that can: `crate::routing::takes_sidechain`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidechain: Option<u32>,
}

impl EffectSlot {
    pub fn set_param_value(&mut self, param_id: u32, value: f32) {
        if let Some(entry) = self.param_values.iter_mut().find(|(id, _)| *id == param_id) {
            entry.1 = value;
        } else {
            self.param_values.push((param_id, value));
        }
    }
}

/// A copy of an insert's signal, after its fader, that goes into another insert.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InsertSend {
    /// The insert it goes to (1-based).
    pub target: u32,
    /// How loud, 0 to 1.5.
    pub level: f32,
}

/// One mixer insert track: a bus that channels can be routed into.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MixerInsert {
    pub volume: f32,
    pub pan: f32,
    pub muted: bool,
    #[serde(default)]
    pub solo: bool,
    /// Stacked effect slots processed in order 0..FX_SLOTS.
    #[serde(default)]
    pub effects: Vec<Option<EffectSlot>>,
    /// A name of its own, for groups. Without one it goes by the instruments in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The insert it goes into (1-based); `None` is the master.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<InsertSend>,
}

impl Default for MixerInsert {
    fn default() -> Self {
        Self {
            volume: 1.0,
            pan: 0.0,
            muted: false,
            solo: false,
            effects: vec![None; FX_SLOTS],
            name: None,
            output: None,
            sends: Vec::new(),
        }
    }
}

/// An instrument channel in the Channel Rack.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Channel {
    pub id: u32,
    pub name: String,
    pub plugin_id: String,
    pub color: [u8; 3],
    pub volume: f32,
    pub pan: f32,
    pub muted: bool,
    pub solo: bool,
    pub param_values: Vec<(u32, f32)>,
    /// Mixer insert this channel feeds (1..=MIXER_INSERTS); `None` goes straight to master.
    #[serde(default)]
    pub mixer_track: Option<u32>,
    /// Audio file played by sampler channels.
    #[serde(default)]
    pub sample_path: Option<String>,
    /// How the sample's length is changed, at the same pitch. `None` plays it as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stretch: Option<crate::stretch::SampleStretch>,
    /// Where the sample is cut, in seconds of the original file, ascending. Middle C (60) plays
    /// the first slice, the next key the second, and so on. Empty: the whole sample, pitched by note.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slices: Vec<f32>,
    /// The channel with the recording that plays in this one's place while it is frozen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<u32>,
    /// File of an external VST2/VST3 plugin, so projects reopen it even if scanning changes.
    #[serde(default)]
    pub plugin_path: Option<String>,
}

impl Channel {
    pub fn set_param_value(&mut self, param_id: u32, value: f32) {
        if let Some(entry) = self.param_values.iter_mut().find(|(id, _)| *id == param_id) {
            entry.1 = value;
        } else {
            self.param_values.push((param_id, value));
        }
    }

    pub fn get_param_value(&self, param_id: u32) -> Option<f32> {
        self.param_values
            .iter()
            .find(|(id, _)| *id == param_id)
            .map(|(_, v)| *v)
    }
}

/// A pattern placed on the playlist: plays `pattern` from `bar` for `length_bars`, looping the
/// pattern if the clip is longer than it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArrangementClip {
    pub id: u32,
    /// Playlist track (0-based); only used for layout and track mutes.
    pub track: u32,
    /// Start, in bars from the song start. Fractional when placed freely (Alt+drag).
    pub bar: f64,
    pub pattern: usize,
    pub length_bars: f64,
    #[serde(default)]
    pub muted: bool,
    /// How far into the pattern the clip starts, in bars: a sound cropped from the left.
    #[serde(default)]
    pub offset_bars: f64,
    /// Fades at the clip's ends, in bars. Only sounds have them, patterns play as they are.
    #[serde(default)]
    pub fade_in_bars: f64,
    #[serde(default)]
    pub fade_out_bars: f64,
}

/// What an automation clip moves. Mixer inserts are 1-based like `Channel::mixer_track`;
/// `bus` 0 is Master, `1..=MIXER_INSERTS` are inserts (like `EngineCommand::SetFxSlot`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AutomationTarget {
    MasterVolume,
    ChannelVolume { channel: u32 },
    ChannelPan { channel: u32 },
    ChannelParam { channel: u32, param: u32 },
    InsertVolume { insert: u32 },
    InsertPan { insert: u32 },
    FxParam { bus: u32, slot: u32, param: u32 },
}

impl AutomationTarget {
    /// The value range of targets whose range is fixed. Plugin parameters bring their own.
    pub fn fixed_range(&self) -> Option<(f32, f32)> {
        match self {
            Self::MasterVolume | Self::ChannelVolume { .. } | Self::InsertVolume { .. } => Some((0.0, 1.5)),
            Self::ChannelPan { .. } | Self::InsertPan { .. } => Some((-1.0, 1.0)),
            Self::ChannelParam { .. } | Self::FxParam { .. } => None,
        }
    }
}

/// A breakpoint: `t` is the position along the clip (0..=1), `v` the value in the clip's
/// `min..=max` range, normalised to 0..=1.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AutomationPoint {
    pub t: f64,
    pub v: f32,
    /// How the curve travels from this point to the next one.
    #[serde(default, skip_serializing_if = "AutomationShape::is_linear")]
    pub shape: AutomationShape,
}

/// The path between two breakpoints.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationShape {
    /// A straight line.
    #[default]
    Linear,
    /// Hold this point's value until the next point, then jump.
    Step,
    /// An ease-in/ease-out curve (smoothstep): flat at both points, steepest in the middle.
    Smooth,
}

impl AutomationShape {
    pub fn is_linear(&self) -> bool {
        *self == AutomationShape::Linear
    }
}

/// A curve on the playlist that drives one parameter while the song plays. Values follow each
/// point's shape (linear by default) up to the next point; after the clip ends the last value is held, until a later clip
/// for the same target takes over.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutomationClip {
    pub id: u32,
    /// Playlist track (0-based), for layout only.
    pub track: u32,
    pub bar: f64,
    pub length_bars: f64,
    pub target: AutomationTarget,
    pub min: f32,
    pub max: f32,
    pub points: Vec<AutomationPoint>,
    #[serde(default)]
    pub muted: bool,
}

/// A knob, fader or wheel of a MIDI controller that moves something in the project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MidiControl {
    /// 0-119, `dspf_host::AFTERTOUCH` or `dspf_host::PITCH_BEND`.
    pub controller: u8,
    /// MIDI channel, 0-15.
    pub channel: u8,
    pub target: AutomationTarget,
}

/// Root project document. Saved as a `.gnote` file by `ghostnote-project`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub bpm: f32,
    pub swing: f32,
    pub master_volume: f32,
    pub metronome: bool,
    pub channels: Vec<Channel>,
    pub patterns: Vec<Pattern>,
    pub active_pattern: usize,
    pub next_channel_id: u32,
    pub next_note_id: u64,
    /// Mixer insert tracks; older project files have none and get defaults.
    #[serde(default)]
    pub mixer: Vec<MixerInsert>,
    /// Stacked mastering effect slots on the Master bus (0..FX_SLOTS).
    #[serde(default)]
    pub master_effects: Vec<Option<EffectSlot>>,
    /// The song: patterns placed on the playlist.
    #[serde(default = "default_arrangement")]
    pub arrangement: Vec<ArrangementClip>,
    /// Muted playlist tracks (0-based).
    #[serde(default)]
    pub muted_tracks: Vec<u32>,
    /// Automation curves on the playlist.
    #[serde(default)]
    pub automation: Vec<AutomationClip>,
    /// Named parts of the song, shown above the playlist. They change nothing in the sound.
    #[serde(default)]
    pub markers: Vec<SongMarker>,
    /// Where the tempo or the time signature changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub time_changes: Vec<crate::tempo::TimeChange>,
    /// What the knobs and faders of a MIDI controller move.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub midi_controls: Vec<MidiControl>,
}

/// How many patterns a project can have.
pub const MAX_PATTERNS: usize = 128;

/// Where a part of the song starts. It lasts until the next marker, or to the end.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SongMarker {
    pub id: u32,
    /// In bars from the song start.
    pub bar: f64,
    pub name: String,
}

fn default_arrangement() -> Vec<ArrangementClip> {
    let clip = |id, track, bar, pattern| ArrangementClip {
        id,
        track,
        bar,
        pattern,
        length_bars: 2.0,
        muted: false, offset_bars: 0.0,
        fade_in_bars: 0.0,
        fade_out_bars: 0.0,
    };
    vec![clip(1, 0, 0.0, 0), clip(2, 0, 2.0, 0), clip(3, 1, 4.0, 1)]
}

impl Project {
    /// An empty project: no channels, one empty pattern and nothing on the playlist.
    /// This is what the app opens with and what File > New gives you.
    pub fn blank() -> Self {
        let mut project = Self {
            name: "Untitled Beat".into(),
            bpm: 120.0,
            swing: 0.0,
            master_volume: 0.85,
            metronome: false,
            channels: Vec::new(),
            patterns: vec![Pattern::new("Pattern 1", 16, &[])],
            active_pattern: 0,
            next_channel_id: 1,
            next_note_id: 1,
            mixer: Vec::new(),
            master_effects: vec![None; FX_SLOTS],
            arrangement: Vec::new(),
            muted_tracks: Vec::new(),
            automation: Vec::new(),
            markers: Vec::new(),
            time_changes: Vec::new(),
            midi_controls: Vec::new(),
        };
        project.normalize();
        project
    }

    /// Creates a starter project with a classic 4-on-the-floor / synth-pop groove
    /// so the user can press Space and hear sound immediately.
    pub fn starter() -> Self {
        let channels = vec![
            Channel {
                id: 1,
                name: "Kick".into(),
                plugin_id: "org.depeche.kick".into(),
                color: [198, 93, 71], // muted terracotta
                volume: 0.95,
                pan: 0.0,
                muted: false,
                solo: false,
                mixer_track: None,
                sample_path: None,
                stretch: None,
                slices: Vec::new(),
                frozen: None,
                plugin_path: None,
                param_values: vec![(0, 48.0), (1, 175.0), (2, 260.0), (3, 28.0)],
            },
            Channel {
                id: 2,
                name: "Snare".into(),
                plugin_id: "org.depeche.snare".into(),
                color: [204, 152, 68], // warm ochre
                volume: 0.82,
                pan: 0.0,
                muted: false,
                solo: false,
                mixer_track: None,
                sample_path: None,
                stretch: None,
                slices: Vec::new(),
                frozen: None,
                plugin_path: None,
                param_values: vec![(0, 185.0), (1, 75.0), (2, 165.0), (3, 22.0)],
            },
            Channel {
                id: 3,
                name: "Closed Hat".into(),
                plugin_id: "org.depeche.hihat".into(),
                color: [122, 162, 142], // muted sage
                volume: 0.72,
                pan: -0.18,
                muted: false,
                solo: false,
                mixer_track: None,
                sample_path: None,
                stretch: None,
                slices: Vec::new(),
                frozen: None,
                plugin_path: None,
                param_values: vec![(0, 48.0), (1, 72.0), (2, 48.0)],
            },
            Channel {
                id: 4,
                name: "Clap".into(),
                plugin_id: "org.depeche.clap".into(),
                color: [176, 126, 152], // dusty mauve
                volume: 0.72,
                pan: 0.16,
                muted: false,
                solo: false,
                mixer_track: None,
                sample_path: None,
                stretch: None,
                slices: Vec::new(),
                frozen: None,
                plugin_path: None,
                param_values: vec![(0, 175.0), (1, 10.0), (2, 58.0)],
            },
            Channel {
                id: 5,
                name: "Bass Synth".into(),
                plugin_id: "org.depeche.sub-synth".into(),
                color: [98, 144, 186], // steel blue
                volume: 0.78,
                pan: 0.0,
                muted: false,
                solo: false,
                mixer_track: None,
                sample_path: None,
                stretch: None,
                slices: Vec::new(),
                frozen: None,
                plugin_path: None,
                param_values: vec![
                    (0, 0.0),    // Saw
                    (1, 1100.0), // Cutoff
                    (2, 34.0),   // Resonance
                    (3, 6.0),    // Detune
                    (4, 4.0),    // Attack
                    (5, 190.0),  // Decay
                    (6, 45.0),   // Sustain
                    (7, 110.0),  // Release
                ],
            },
            Channel {
                id: 6,
                name: "Lead Synth".into(),
                plugin_id: "org.depeche.sub-synth".into(),
                color: [145, 168, 92], // olive green
                volume: 0.65,
                pan: 0.12,
                muted: false,
                solo: false,
                mixer_track: None,
                sample_path: None,
                stretch: None,
                slices: Vec::new(),
                frozen: None,
                plugin_path: None,
                param_values: vec![
                    (0, 1.0),    // Square
                    (1, 3600.0), // Cutoff
                    (2, 18.0),   // Resonance
                    (3, 10.0),   // Detune
                    (4, 12.0),   // Attack
                    (5, 240.0),  // Decay
                    (6, 55.0),   // Sustain
                    (7, 260.0),  // Release
                ],
            },
        ];

        let ids: Vec<u32> = channels.iter().map(|c| c.id).collect();
        let mut pat1 = Pattern::new("Pattern 1", 16, &ids);

        // Kick: 4-on-the-floor
        if let Some(t) = pat1.track_mut(1) {
            for s in [0, 4, 8, 12] {
                t.steps[s].active = true;
            }
        }
        // Snare: beats 2 and 4
        if let Some(t) = pat1.track_mut(2) {
            for s in [4, 12] {
                t.steps[s].active = true;
            }
        }
        // Hi-Hat: offbeat 8ths + ghost 16ths
        if let Some(t) = pat1.track_mut(3) {
            for s in [0, 2, 4, 6, 8, 10, 12, 14, 15] {
                t.steps[s].active = true;
                t.steps[s].velocity = if s % 4 == 2 { 0.95 } else { 0.55 };
            }
        }
        // Clap: layered on beat 4
        if let Some(t) = pat1.track_mut(4) {
            t.steps[12].active = true;
            t.steps[12].velocity = 0.8;
        }

        // Bassline in Piano Roll (A minor synth-pop pulse)
        let mut next_note_id = 1u64;
        if let Some(t) = pat1.track_mut(5) {
            let bass_notes = [
                (45u8, 0.0f32, 1.5f32, 0.90f32), // A2
                (45, 2.0, 1.0, 0.78),
                (48, 4.0, 1.5, 0.85),            // C3
                (45, 6.0, 1.5, 0.82),            // A2
                (41, 8.0, 1.5, 0.90),            // F2
                (41, 10.0, 1.0, 0.75),
                (43, 12.0, 1.5, 0.88),           // G2
                (45, 14.0, 1.5, 0.82),           // A2
            ];
            for (pitch, start, dur, vel) in bass_notes {
                t.notes.push(PianoNote {
                    id: next_note_id,
                    pitch,
                    start_step: start,
                    duration_steps: dur,
                    velocity: vel,
                });
                next_note_id += 1;
            }
        }

        // Sparse lead melody in Piano Roll
        if let Some(t) = pat1.track_mut(6) {
            let lead_notes = [
                (69u8, 0.0f32, 2.0f32, 0.75f32), // A4
                (72, 3.0, 1.5, 0.72),            // C5
                (76, 6.0, 2.0, 0.80),            // E5
                (74, 10.0, 2.0, 0.74),           // D5
                (72, 13.0, 2.5, 0.78),           // C5
            ];
            for (pitch, start, dur, vel) in lead_notes {
                t.notes.push(PianoNote {
                    id: next_note_id,
                    pitch,
                    start_step: start,
                    duration_steps: dur,
                    velocity: vel,
                });
                next_note_id += 1;
            }
        }

        let pat2 = Pattern::new("Pattern 2", 16, &ids);
        let pat3 = Pattern::new("Pattern 3", 16, &ids);
        let pat4 = Pattern::new("Pattern 4", 16, &ids);

        let mut project = Self {
            name: "Untitled Beat".into(),
            bpm: 122.0,
            swing: 0.0,
            master_volume: 0.85,
            metronome: false,
            channels,
            patterns: vec![pat1, pat2, pat3, pat4],
            active_pattern: 0,
            next_channel_id: 7,
            next_note_id,
            mixer: Vec::new(),
            master_effects: vec![None; FX_SLOTS],
            arrangement: default_arrangement(),
            muted_tracks: Vec::new(),
            automation: Vec::new(),
            markers: Vec::new(),
            time_changes: Vec::new(),
            midi_controls: Vec::new(),
        };
        project.normalize();
        project
    }

    /// Fills in mixer inserts for projects that predate them and drops invalid routes.
    /// Channels in such projects are routed to inserts 1, 2, 3… in rack order.
    pub fn normalize(&mut self) {
        if self.mixer.is_empty() {
            for (i, ch) in self.channels.iter_mut().enumerate() {
                if ch.mixer_track.is_none() && i < MIXER_INSERTS {
                    ch.mixer_track = Some(i as u32 + 1);
                }
            }
        }
        self.mixer.resize(MIXER_INSERTS, MixerInsert::default());
        for ins in &mut self.mixer {
            ins.effects.resize(FX_SLOTS, None);
        }
        self.master_effects.resize(FX_SLOTS, None);
        let ids: Vec<u32> = self.channels.iter().map(|c| c.id).collect();
        for ch in &mut self.channels {
            ch.frozen = ch.frozen.filter(|by| *by != ch.id && ids.contains(by));
        }
        self.midi_controls.retain(|m| match m.target {
            AutomationTarget::ChannelVolume { channel } | AutomationTarget::ChannelPan { channel } | AutomationTarget::ChannelParam { channel, .. } => ids.contains(&channel),
            _ => true,
        });
        self.markers.retain(|m| m.bar.is_finite() && m.bar >= 0.0);
        self.markers.sort_by(|a, b| a.bar.total_cmp(&b.bar));
        crate::tempo::clean_changes(&mut self.time_changes);
        crate::routing::sanitize(&mut self.mixer, &mut self.master_effects);
        for ch in &mut self.channels {
            if let Some(t) = ch.mixer_track {
                if t == 0 || t as usize > MIXER_INSERTS {
                    ch.mixer_track = None;
                }
            }
        }
    }

    /// Lowest insert no channel is routed to yet, one without effects if there is any: they were
    /// put there for something. Groups and tracks that others send to are not free.
    pub fn free_mixer_track(&self) -> Option<u32> {
        let fed = |t: &u32| {
            self.mixer.iter().any(|m| m.output == Some(*t) || m.sends.iter().any(|s| s.target == *t))
                || self.mixer.get(*t as usize - 1).is_some_and(|m| m.name.is_some())
        };
        let free = |t: &u32| !self.channels.iter().any(|c| c.mixer_track == Some(*t)) && !fed(t);
        let bare = |t: &u32| self.mixer.get(*t as usize - 1).is_none_or(|m| m.effects.iter().all(Option::is_none));
        let all = 1..=MIXER_INSERTS as u32;
        all.clone().find(|t| free(t) && bare(t)).or_else(|| all.clone().find(free))
    }

    pub fn active_pattern(&self) -> &Pattern {
        &self.patterns[self.active_pattern.min(self.patterns.len().saturating_sub(1))]
    }

    pub fn active_pattern_mut(&mut self) -> &mut Pattern {
        let idx = self
            .active_pattern
            .min(self.patterns.len().saturating_sub(1));
        &mut self.patterns[idx]
    }

    pub fn alloc_note_id(&mut self) -> u64 {
        let id = self.next_note_id;
        self.next_note_id += 1;
        id
    }

    pub fn alloc_channel_id(&mut self) -> u32 {
        let id = self.next_channel_id;
        self.next_channel_id += 1;
        id
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(data: &str) -> Result<Self, serde_json::Error> {
        let mut project: Self = serde_json::from_str(data)?;
        project.normalize();
        Ok(project)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starter_project_json_round_trip() {
        let proj = Project::starter();
        let json = proj.to_json().expect("serialize starter project");
        let parsed = Project::from_json(&json).expect("deserialize starter project");
        assert_eq!(parsed.channels.len(), proj.channels.len());
        assert_eq!(parsed.patterns.len(), proj.patterns.len());
        assert_eq!(parsed.bpm, proj.bpm);
        assert_eq!(parsed.mixer.len(), MIXER_INSERTS);
    }

    #[test]
    fn blank_project_is_empty_but_complete() {
        let p = Project::blank();
        assert!(p.channels.is_empty() && p.arrangement.is_empty());
        assert_eq!(p.patterns.len(), 1);
        assert!(p.patterns[0].tracks.is_empty());
        assert_eq!(p.mixer.len(), MIXER_INSERTS);
        let back = Project::from_json(&p.to_json().unwrap()).unwrap();
        assert_eq!(back.patterns.len(), 1);
    }

    #[test]
    fn legacy_project_gets_sequential_routing() {
        let mut proj = Project::starter();
        proj.mixer.clear();
        for ch in &mut proj.channels {
            ch.mixer_track = None;
        }
        let mut value: serde_json::Value = serde_json::from_str(&proj.to_json().unwrap()).unwrap();
        value.as_object_mut().unwrap().remove("mixer");
        for ch in value["channels"].as_array_mut().unwrap() {
            ch.as_object_mut().unwrap().remove("mixer_track");
        }
        let loaded = Project::from_json(&value.to_string()).unwrap();
        let routes: Vec<_> = loaded.channels.iter().map(|c| c.mixer_track).collect();
        assert_eq!(routes[0], Some(1));
        assert_eq!(routes[2], Some(3));
        assert_eq!(loaded.mixer.len(), MIXER_INSERTS);
    }
}

impl Project {
    /// Removes a pattern and the clips that play it. Clips refer to patterns by index, so the
    /// ones after it are renumbered. `None` if there is no such pattern or it is the only one.
    pub fn delete_pattern(&mut self, index: usize) -> Option<Pattern> {
        if self.patterns.len() <= 1 || index >= self.patterns.len() {
            return None;
        }
        let removed = self.patterns.remove(index);
        self.arrangement.retain(|c| c.pattern != index);
        for clip in &mut self.arrangement {
            if clip.pattern > index {
                clip.pattern -= 1;
            }
        }
        if self.active_pattern > index || self.active_pattern >= self.patterns.len() {
            self.active_pattern = self.active_pattern.saturating_sub(1);
        }
        Some(removed)
    }
}

#[cfg(test)]
mod delete_pattern_tests {
    use super::*;

    fn project() -> Project {
        let mut p = Project::starter();
        p.patterns = ["a", "b", "c"].iter().map(|n| Pattern::new(n.to_string(), 16, &[])).collect();
        p.arrangement = [0usize, 1, 2, 1]
            .iter()
            .enumerate()
            .map(|(i, &pattern)| ArrangementClip {
                id: i as u32 + 1,
                track: 0,
                bar: i as f64,
                pattern,
                length_bars: 1.0,
                muted: false,
                offset_bars: 0.0,
                fade_in_bars: 0.0,
                fade_out_bars: 0.0,
            })
            .collect();
        p
    }

    fn clips(p: &Project) -> Vec<(u32, String)> {
        p.arrangement.iter().map(|c| (c.id, p.patterns[c.pattern].name.clone())).collect()
    }

    #[test]
    fn its_clips_go_and_the_others_keep_their_pattern() {
        let mut p = project();
        assert_eq!(p.delete_pattern(1).unwrap().name, "b");
        assert_eq!(clips(&p), vec![(1, "a".to_string()), (3, "c".to_string())]);
    }

    #[test]
    fn deleting_the_first_renumbers_everything() {
        let mut p = project();
        p.delete_pattern(0);
        assert_eq!(clips(&p), vec![(2, "b".to_string()), (3, "c".to_string()), (4, "b".to_string())]);
    }

    #[test]
    fn the_active_pattern_stays_the_same_one() {
        let mut p = project();
        p.active_pattern = 2;
        p.delete_pattern(0);
        assert_eq!(p.patterns[p.active_pattern].name, "c");
    }

    #[test]
    fn deleting_the_active_last_pattern_selects_the_one_before() {
        let mut p = project();
        p.active_pattern = 2;
        p.delete_pattern(2);
        assert_eq!(p.patterns[p.active_pattern].name, "b");
    }

    #[test]
    fn the_only_pattern_stays() {
        let mut p = project();
        p.patterns.truncate(1);
        assert!(p.delete_pattern(0).is_none());
        assert_eq!(p.patterns.len(), 1);
    }
}
