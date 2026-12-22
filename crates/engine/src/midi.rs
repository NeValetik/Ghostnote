//! Standard MIDI Files: export the song (or one pattern) and import `.mid` files as patterns.
//!
//! Only what a DAW needs: formats 0 and 1, notes, track names and the first tempo. Controllers,
//! pitch bend and sysex are skipped on import and never written.

use std::collections::HashMap;

use crate::model::{MAX_PATTERNS, ArrangementClip, Channel, ChannelPattern, Pattern, PianoNote, Project};
use crate::render::{STEPS_PER_BAR, SongSchedule};
use crate::tempo::{Signature, TimeChange, clean_changes};

/// Ticks per quarter note on export. One 16th-note step is `PPQ / 4` ticks.
pub const PPQ: u16 = 480;
const MAX_IMPORT_CHANNELS: usize = 32;

// ---------------------------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct MidiNote {
    pub start_tick: u64,
    pub length_ticks: u64,
    pub pitch: u8,
    /// 1..=127.
    pub velocity: u8,
    /// MIDI channel 0..=15 (channel 10, index 9, is drums by convention).
    pub channel: u8,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MidiTrack {
    pub name: String,
    pub notes: Vec<MidiNote>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MidiFile {
    /// Ticks per quarter note.
    pub ppq: u16,
    /// The first tempo in the file, in beats per minute.
    pub bpm: Option<f32>,
    pub tracks: Vec<MidiTrack>,
    /// Every tempo and time signature, with its tick, in order.
    pub changes: Vec<(u64, Change)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    Tempo(f32),
    Signature(Signature),
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn u8(&mut self) -> Result<u8, String> {
        let b = *self.data.get(self.pos).ok_or("The MIDI file ends in the middle of an event")?;
        self.pos += 1;
        Ok(b)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.data.len()).ok_or("The MIDI file is truncated")?;
        let out = &self.data[self.pos..end];
        self.pos = end;
        Ok(out)
    }

    fn vlq(&mut self) -> Result<u64, String> {
        let mut value = 0u64;
        for _ in 0..4 {
            let b = self.u8()?;
            value = (value << 7) | (b & 0x7f) as u64;
            if b & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err("A MIDI delta time is longer than four bytes".into())
    }

    fn be16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn be32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// Parses a Standard MIDI File.
pub fn parse(bytes: &[u8]) -> Result<MidiFile, String> {
    let mut r = Reader { data: bytes, pos: 0 };
    if r.take(4).ok() != Some(b"MThd") {
        return Err("This is not a MIDI file (no MThd header)".into());
    }
    let header_len = r.be32()? as usize;
    if header_len < 6 {
        return Err("The MIDI header is too short".into());
    }
    let format = r.be16()?;
    let track_count = r.be16()?;
    let division = r.be16()?;
    r.take(header_len - 6)?;
    if format > 2 {
        return Err(format!("MIDI format {format} is not supported"));
    }
    if division & 0x8000 != 0 {
        return Err("MIDI files timed in SMPTE frames are not supported, only ticks per beat".into());
    }
    if division == 0 {
        return Err("The MIDI file has no time division".into());
    }

    let mut changes = Vec::new();
    let mut tracks = Vec::new();
    for _ in 0..track_count {
        if r.pos >= bytes.len() {
            break;
        }
        let tag = r.take(4)?;
        let len = r.be32()? as usize;
        let body = r.take(len.min(bytes.len() - r.pos))?;
        if tag != b"MTrk" {
            continue; // unknown chunk: skipped
        }
        tracks.push(parse_track(body, &mut changes)?);
    }
    changes.sort_by_key(|c| c.0);
    let bpm = changes.iter().find_map(|(_, c)| if let Change::Tempo(bpm) = c { Some(*bpm) } else { None });
    Ok(MidiFile { ppq: division, bpm, tracks, changes })
}

fn parse_track(body: &[u8], changes: &mut Vec<(u64, Change)>) -> Result<MidiTrack, String> {
    let mut r = Reader { data: body, pos: 0 };
    let mut track = MidiTrack::default();
    let mut tick = 0u64;
    let mut running = 0u8;
    // Notes that have started and not ended, per (channel, pitch), oldest first.
    let mut open: HashMap<(u8, u8), Vec<(u64, u8)>> = HashMap::new();

    while r.pos < body.len() {
        tick += r.vlq()?;
        let mut status = r.u8()?;
        if status < 0x80 {
            // Running status: this byte is already the first data byte.
            if running == 0 {
                return Err("A MIDI event has no status byte".into());
            }
            r.pos -= 1;
            status = running;
        }
        match status {
            0xFF => {
                let kind = r.u8()?;
                let len = r.vlq()? as usize;
                let data = r.take(len)?;
                match kind {
                    0x03 if track.name.is_empty() => track.name = String::from_utf8_lossy(data).trim().to_string(),
                    0x51 if data.len() == 3 => {
                        let micros = u32::from_be_bytes([0, data[0], data[1], data[2]]);
                        if micros > 0 {
                            changes.push((tick, Change::Tempo(60_000_000.0 / micros as f32)));
                        }
                    }
                    0x58 if data.len() >= 2 && data[1] < 8 => {
                        let signature = Signature { beats: data[0], unit: 1 << data[1] };
                        if signature.is_valid() {
                            changes.push((tick, Change::Signature(signature)));
                        }
                    }
                    0x2F => break,
                    _ => {}
                }
            }
            0xF0 | 0xF7 => {
                let len = r.vlq()? as usize;
                r.take(len)?;
            }
            0x80..=0xEF => {
                running = status;
                let channel = status & 0x0f;
                match status & 0xf0 {
                    0x80 | 0x90 => {
                        let pitch = r.u8()? & 0x7f;
                        let velocity = r.u8()? & 0x7f;
                        let on = status & 0xf0 == 0x90 && velocity > 0;
                        if on {
                            open.entry((channel, pitch)).or_default().push((tick, velocity));
                        } else if let Some(stack) = open.get_mut(&(channel, pitch)) {
                            if !stack.is_empty() {
                                let (start, velocity) = stack.remove(0);
                                track.notes.push(MidiNote {
                                    start_tick: start,
                                    length_ticks: tick.saturating_sub(start),
                                    pitch,
                                    velocity,
                                    channel,
                                });
                            }
                        }
                    }
                    0xA0 | 0xB0 | 0xE0 => {
                        r.take(2)?;
                    }
                    _ => {
                        r.take(1)?; // program change, channel pressure
                    }
                }
            }
            _ => return Err(format!("Unexpected MIDI status byte {status:#04x}")),
        }
    }
    // Notes still sounding at the end of the track end with it.
    for ((channel, pitch), stack) in open {
        for (start, velocity) in stack {
            track.notes.push(MidiNote { start_tick: start, length_ticks: tick.saturating_sub(start), pitch, velocity, channel });
        }
    }
    track.notes.sort_by_key(|n| (n.start_tick, n.pitch, n.channel));
    Ok(track)
}

// ---------------------------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------------------------

fn push_vlq(out: &mut Vec<u8>, mut value: u64) {
    let mut bytes = [0u8; 10];
    let mut n = 0;
    bytes[n] = (value & 0x7f) as u8;
    value >>= 7;
    n += 1;
    while value > 0 {
        bytes[n] = (value & 0x7f) as u8 | 0x80;
        value >>= 7;
        n += 1;
    }
    out.extend(bytes[..n].iter().rev());
}

fn meta(out: &mut Vec<u8>, delta: u64, kind: u8, data: &[u8]) {
    push_vlq(out, delta);
    out.extend([0xFF, kind]);
    push_vlq(out, data.len() as u64);
    out.extend(data);
}

fn chunk(file: &mut Vec<u8>, body: Vec<u8>) {
    file.extend(b"MTrk");
    file.extend((body.len() as u32).to_be_bytes());
    file.extend(body);
}

fn looks_like_drums(ch: &Channel) -> bool {
    let id = ch.plugin_id.to_lowercase();
    let name = ch.name.to_lowercase();
    ["kick", "snare", "hihat", "hat", "clap", "drum", "perc", "tom", "crash", "rim", "cymbal", "cowbell", "shaker", "tambourine", "conga", "bongo"]
        .iter()
        .any(|k| id.contains(k) || name.contains(k))
}

/// The whole arrangement as a format-1 file: a tempo track and one track per instrument that
/// plays. Notes follow the playlist exactly, swing included.
pub fn write_song(project: &Project) -> Result<Vec<u8>, String> {
    let project = &project.thawed();
    let song = SongSchedule::build(project);
    if song.length_steps <= 0.0 {
        return Err("The arrangement is empty: place some patterns on the playlist first".into());
    }
    let ticks_per_step = PPQ as f64 / 4.0;
    let bar_ticks = (PPQ as u64) * 4;

    let mut tracks: Vec<Vec<u8>> = Vec::new();

    // Track 0: name, tempo, time signature.
    let mut conductor = Vec::new();
    meta(&mut conductor, 0, 0x03, project.name.as_bytes());
    let mut changes = project.time_changes.clone();
    clean_changes(&mut changes);
    changes.retain(|c| c.bar * (STEPS_PER_BAR as f64) < song.length_steps);
    let start = TimeChange { id: 0, bar: 0.0, bpm: Some(project.bpm), signature: Some(song.beats.signature_at(0.0)) };
    let mut last = 0u64;
    for c in std::iter::once(&start).chain(changes.iter().filter(|c| c.bar > 0.0)) {
        let tick = (c.bar * bar_ticks as f64).round() as u64;
        if let Some(bpm) = c.bpm {
            let micros = (60_000_000.0 / bpm.clamp(40.0, 260.0) as f64).round() as u32;
            meta(&mut conductor, tick - last, 0x51, &micros.to_be_bytes()[1..]);
            last = tick;
        }
        if let Some(s) = c.signature {
            // With the metronome clicking every beat, and quarters written the usual way.
            meta(&mut conductor, tick - last, 0x58, &[s.beats, s.unit.trailing_zeros() as u8, 96 / s.unit, 8]);
            last = tick;
        }
    }
    let song_ticks = (song.length_steps * ticks_per_step).round() as u64;
    meta(&mut conductor, song_ticks.div_ceil(bar_ticks) * bar_ticks - last, 0x2F, &[]);
    tracks.push(conductor);

    let mut melodic = 0u8;
    for ch in &project.channels {
        let Some(events) = song.events.get(&ch.id).filter(|e| !e.is_empty()) else { continue };
        let channel = if looks_like_drums(ch) {
            9
        } else {
            let c = melodic % 15; // 0..=14 skips 9 when shifted below
            melodic += 1;
            if c >= 9 { c + 1 } else { c }
        };

        // Pair each note-on with its note-off (first in, first out per pitch).
        let mut open: HashMap<u8, Vec<(u64, u8)>> = HashMap::new();
        let mut notes: Vec<(u64, u64, u8, u8)> = Vec::new(); // start, end, pitch, velocity
        for e in events {
            let tick = (e.step * ticks_per_step).round() as u64;
            if e.on {
                open.entry(e.note).or_default().push((tick, (e.velocity.clamp(0.0, 1.0) * 127.0).round().max(1.0) as u8));
            } else if let Some(stack) = open.get_mut(&e.note) {
                if !stack.is_empty() {
                    let (start, velocity) = stack.remove(0);
                    let pitch = if channel == 9 { gm_note(ch, e.note) } else { e.note };
                    notes.push((start, tick.max(start + 1), pitch, velocity));
                }
            }
        }
        if notes.is_empty() {
            continue;
        }

        // Turn notes into timed on/off events, offs before ons at the same tick.
        let mut timeline: Vec<(u64, bool, u8, u8)> = Vec::new();
        for (start, end, pitch, velocity) in notes {
            timeline.push((start, true, pitch, velocity));
            timeline.push((end, false, pitch, 0));
        }
        timeline.sort_by_key(|&(tick, on, pitch, _)| (tick, on, pitch));

        let mut body = Vec::new();
        meta(&mut body, 0, 0x03, ch.name.as_bytes());
        let mut last = 0u64;
        for (tick, on, pitch, velocity) in timeline {
            push_vlq(&mut body, tick - last);
            last = tick;
            body.extend([if on { 0x90 } else { 0x80 } | channel, pitch & 0x7f, if on { velocity } else { 0 }]);
        }
        meta(&mut body, 0, 0x2F, &[]);
        tracks.push(body);
    }

    let mut file = Vec::new();
    file.extend(b"MThd");
    file.extend(6u32.to_be_bytes());
    file.extend(1u16.to_be_bytes());
    file.extend((tracks.len() as u16).to_be_bytes());
    file.extend(PPQ.to_be_bytes());
    for body in tracks {
        chunk(&mut file, body);
    }
    Ok(file)
}

/// One pattern, played once from its start, as a MIDI file.
pub fn write_pattern(project: &Project, pattern: usize) -> Result<Vec<u8>, String> {
    let pat = project.patterns.get(pattern).ok_or("No such pattern")?;
    let bars = (pat.effective_len_steps() as f64 / 16.0).ceil().max(1.0);
    let mut solo = project.clone();
    solo.arrangement = vec![ArrangementClip { id: 1, track: 0, bar: 0.0, pattern, length_bars: bars, muted: false, offset_bars: 0.0, fade_in_bars: 0.0, fade_out_bars: 0.0 }];
    solo.muted_tracks.clear();
    solo.automation.clear();
    solo.name = format!("{} - {}", project.name, pat.name);
    write_song(&solo)
}

// ---------------------------------------------------------------------------------------------
// Importing
// ---------------------------------------------------------------------------------------------

/// A note ready for the piano roll.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedNote {
    pub pitch: u8,
    pub start_step: f32,
    pub duration_steps: f32,
    pub velocity: f32,
}

/// An instrument the import wants to create, with its notes.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedChannel {
    pub name: String,
    pub plugin_id: String,
    /// Settings that differ from the instrument's defaults.
    pub params: Vec<(u32, f32)>,
    pub notes: Vec<PlannedNote>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportPlan {
    /// The pattern's name (the file name).
    pub name: String,
    /// Tempo from the file, if it had one.
    pub bpm: Option<f32>,
    /// Where the tempo or the time signature changes in it.
    pub changes: Vec<TimeChange>,
    /// Length in bars, rounded up.
    pub bars: u32,
    pub channels: Vec<PlannedChannel>,
    pub warnings: Vec<String>,
}

const SYNTH: &str = "org.depeche.sub-synth";
const KICK: &str = "org.depeche.kick";
const SNARE: &str = "org.depeche.snare";
const HIHAT: &str = "org.depeche.hihat";
const CLAP: &str = "org.depeche.clap";
const TOM: &str = "org.depeche.tom";
const CYMBAL: &str = "org.depeche.cymbal";
const PERCUSSION: &str = "org.depeche.percussion";

/// How one of our instruments plays a General MIDI percussion note.
struct GmDrum {
    gm: u8,
    plugin: &'static str,
    channel: &'static str,
    params: &'static [(u32, f32)],
    /// The pitch to play it at; 60 is the instrument's own.
    note: u8,
}

const fn gm(gm: u8, plugin: &'static str, channel: &'static str, params: &'static [(u32, f32)], note: u8) -> GmDrum {
    GmDrum { gm, plugin, channel, params, note }
}

/// The General MIDI drum map. The first of several entries for a sound is the one it is exported as.
const GM_DRUMS: &[GmDrum] = &[
    gm(36, KICK, "Kick", &[], 60),
    gm(35, KICK, "Kick", &[], 60),
    gm(38, SNARE, "Snare", &[], 60),
    gm(40, SNARE, "Snare", &[], 60),
    gm(39, CLAP, "Clap", &[], 60),
    gm(42, HIHAT, "Hi-Hat", &[], 60),
    gm(44, HIHAT, "Hi-Hat", &[], 60),
    gm(46, HIHAT, "Open Hat", &[(0, 380.0)], 60),
    gm(41, TOM, "Toms", &[], 53),
    gm(43, TOM, "Toms", &[], 55),
    gm(45, TOM, "Toms", &[], 58),
    gm(47, TOM, "Toms", &[], 60),
    gm(48, TOM, "Toms", &[], 63),
    gm(50, TOM, "Toms", &[], 66),
    gm(65, TOM, "Timbales", &[(0, 260.0), (2, 420.0), (3, 60.0)], 64),
    gm(66, TOM, "Timbales", &[(0, 260.0), (2, 420.0), (3, 60.0)], 60),
    gm(49, CYMBAL, "Crash", &[], 60),
    gm(57, CYMBAL, "Crash", &[], 62),
    gm(55, CYMBAL, "Splash", &[(0, 800.0), (1, 80.0), (2, 0.0)], 60),
    gm(52, CYMBAL, "China", &[(0, 1500.0), (1, 25.0), (2, 0.0), (3, 100.0)], 60),
    gm(51, CYMBAL, "Ride", &[(0, 1900.0), (1, 70.0), (2, 45.0), (3, 25.0)], 60),
    gm(59, CYMBAL, "Ride", &[(0, 1900.0), (1, 70.0), (2, 45.0), (3, 25.0)], 62),
    gm(53, CYMBAL, "Ride Bell", &[(0, 1500.0), (1, 60.0), (2, 100.0), (3, 10.0)], 60),
    gm(37, PERCUSSION, "Rimshot", &[(0, 0.0)], 60),
    gm(56, PERCUSSION, "Cowbell", &[(0, 1.0)], 60),
    gm(67, PERCUSSION, "Agogo", &[(0, 1.0), (1, 7.0)], 65),
    gm(68, PERCUSSION, "Agogo", &[(0, 1.0), (1, 7.0)], 60),
    gm(76, PERCUSSION, "Wood Block", &[(0, 2.0)], 60),
    gm(77, PERCUSSION, "Wood Block", &[(0, 2.0)], 55),
    gm(75, PERCUSSION, "Claves", &[(0, 2.0), (1, 12.0)], 60),
    gm(70, PERCUSSION, "Shaker", &[(0, 3.0)], 60),
    gm(69, PERCUSSION, "Shaker", &[(0, 3.0)], 60),
    gm(54, PERCUSSION, "Tambourine", &[(0, 4.0)], 60),
    gm(63, PERCUSSION, "Congas", &[(0, 5.0)], 60),
    gm(62, PERCUSSION, "Congas", &[(0, 5.0)], 61),
    gm(64, PERCUSSION, "Congas", &[(0, 5.0)], 55),
    gm(60, PERCUSSION, "Bongos", &[(0, 5.0), (1, 9.0), (2, 60.0)], 65),
    gm(61, PERCUSSION, "Bongos", &[(0, 5.0), (1, 9.0), (2, 60.0)], 60),
    gm(81, PERCUSSION, "Triangle", &[(0, 6.0)], 60),
    gm(80, PERCUSSION, "Triangle", &[(0, 6.0)], 60),
];

/// The settings that tell the drums of one instrument apart: their id, default, and how much of a
/// difference makes it another drum.
const TELLING: &[(&str, u32, f32, f32)] = &[
    (HIHAT, 0, 55.0, 300.0),
    (TOM, 0, 130.0, 100.0),
    (TOM, 3, 35.0, 50.0),
    (CYMBAL, 0, 2400.0, 2000.0),
    (CYMBAL, 1, 60.0, 60.0),
    (CYMBAL, 2, 10.0, 30.0),
    (CYMBAL, 3, 80.0, 60.0),
    (PERCUSSION, 0, 1.0, 0.01),
    (PERCUSSION, 1, 0.0, 8.0),
];

/// Names that say what a channel of another instrument (a sampler, say) plays.
const DRUM_NAMES: &[(&str, u8)] = &[
    ("kick", 36),
    ("snare", 38),
    ("clap", 39),
    ("open hat", 46),
    ("open hi", 46),
    ("hat", 42),
    ("crash", 49),
    ("ride", 51),
    ("cymbal", 49),
    ("cowbell", 56),
    ("rim", 37),
    ("shaker", 70),
    ("tambourine", 54),
    ("conga", 63),
    ("bongo", 61),
    ("triangle", 81),
    ("tom", 47),
];

/// The General MIDI note for a drum hit, so that other programs play the right drum.
fn gm_note(ch: &Channel, note: u8) -> u8 {
    let set = |list: &[(u32, f32)], id: u32, default: f32| list.iter().find(|(p, _)| *p == id).map_or(default, |(_, v)| *v);
    // How far the channel's settings and the pitch are from an entry of the map.
    let distance = |d: &GmDrum| {
        let telling = TELLING.iter().filter(|t| t.0 == d.plugin);
        let settings: f32 = telling.map(|&(_, id, default, much)| (set(&ch.param_values, id, default) - set(d.params, id, default)).abs() / much).sum();
        settings + (d.note as f32 - note as f32).abs() * 0.01
    };
    let ours = GM_DRUMS.iter().filter(|d| d.plugin == ch.plugin_id).min_by(|a, b| distance(a).total_cmp(&distance(b)));
    if let Some(d) = ours {
        return d.gm;
    }
    let name = ch.name.to_lowercase();
    // Another pitch than a plain hit's was chosen on purpose.
    DRUM_NAMES.iter().find(|(word, _)| note == 60 && name.contains(word)).map_or(note, |(_, gm)| *gm)
}

/// Decides which instruments a MIDI file becomes: one synth per melodic track, and the drum
/// channel split into one instrument per kind of drum.
pub fn plan_import(file: &MidiFile, name: &str) -> ImportPlan {
    let step_ticks = file.ppq as f64 / 4.0;
    let mut warnings = Vec::new();
    let mut channels: Vec<PlannedChannel> = Vec::new();
    let mut skipped_drums = 0usize;
    let mut end_step = 0.0f64;

    let note_of = |n: &MidiNote| PlannedNote {
        pitch: n.pitch,
        start_step: (n.start_tick as f64 / step_ticks) as f32,
        duration_steps: ((n.length_ticks as f64 / step_ticks) as f32).max(0.25),
        velocity: (n.velocity as f32 / 127.0).clamp(0.05, 1.0),
    };

    for (i, track) in file.tracks.iter().enumerate() {
        let melodic: Vec<&MidiNote> = track.notes.iter().filter(|n| n.channel != 9).collect();
        if !melodic.is_empty() {
            let label = if track.name.is_empty() { format!("Track {}", i + 1) } else { track.name.clone() };
            channels.push(PlannedChannel { name: label, plugin_id: SYNTH.into(), params: Vec::new(), notes: melodic.iter().map(|n| note_of(n)).collect() });
        }
        for n in track.notes.iter().filter(|n| n.channel == 9) {
            match GM_DRUMS.iter().find(|d| d.gm == n.pitch) {
                Some(d) => {
                    let idx = match channels.iter().position(|c| c.plugin_id == d.plugin && c.name == d.channel) {
                        Some(idx) => idx,
                        None => {
                            channels.push(PlannedChannel { name: d.channel.into(), plugin_id: d.plugin.into(), params: d.params.to_vec(), notes: Vec::new() });
                            channels.len() - 1
                        }
                    };
                    channels[idx].notes.push(PlannedNote { pitch: d.note, duration_steps: 0.5, ..note_of(n) });
                }
                None => skipped_drums += 1,
            }
        }
    }
    if skipped_drums > 0 {
        warnings.push(format!("{skipped_drums} hits of rare percussion (whistles, cuica, guiro) were skipped: Ghostnote has no instrument for them"));
    }
    if channels.len() > MAX_IMPORT_CHANNELS {
        warnings.push(format!("Only the first {MAX_IMPORT_CHANNELS} of {} instruments were imported", channels.len()));
        channels.truncate(MAX_IMPORT_CHANNELS);
    }
    for c in &mut channels {
        c.notes.sort_by(|a, b| a.start_step.total_cmp(&b.start_step).then(a.pitch.cmp(&b.pitch)));
        for n in &c.notes {
            end_step = end_step.max((n.start_step + n.duration_steps) as f64);
        }
    }
    if file.tracks.iter().filter(|t| !t.notes.is_empty()).count() == 0 {
        warnings.push("The file has no notes".into());
    }
    ImportPlan {
        name: name.to_string(),
        bpm: file.bpm,
        changes: plan_changes(file),
        bars: ((end_step / 16.0).ceil() as u32).max(1),
        channels,
        warnings,
    }
}

/// The changes as the project keeps them, on the nearest sixteenth. The first tempo is that of the
/// whole song, and a signature only counts where it is a new one.
fn plan_changes(file: &MidiFile) -> Vec<TimeChange> {
    let mut out: Vec<TimeChange> = Vec::new();
    let mut tempo = file.bpm;
    let mut signature = Signature::default();
    for (tick, change) in &file.changes {
        let bar = (*tick as f64 / file.ppq as f64 * 4.0).round() / STEPS_PER_BAR as f64;
        let mut c = TimeChange { id: out.len() as u32 + 1, bar, bpm: None, signature: None };
        match change {
            Change::Tempo(bpm) if Some(*bpm) != tempo => {
                tempo = Some(*bpm);
                c.bpm = tempo;
            }
            Change::Signature(s) if *s != signature => {
                signature = *s;
                c.signature = Some(*s);
            }
            _ => continue,
        }
        out.push(c);
    }
    clean_changes(&mut out);
    out
}

/// Adds the imported notes to the project as a new pattern, placed after everything already on
/// the playlist. `channel_ids[i]` is the project channel created for `plan.channels[i]`.
/// Returns the new pattern's index.
pub fn apply_import(project: &mut Project, plan: &ImportPlan, channel_ids: &[u32]) -> Result<usize, String> {
    if project.patterns.len() >= MAX_PATTERNS {
        return Err(format!("The project already has {MAX_PATTERNS} patterns; delete one first"));
    }
    if channel_ids.len() != plan.channels.len() {
        return Err("Every imported instrument needs a channel".into());
    }
    let all_ids: Vec<u32> = project.channels.iter().map(|c| c.id).collect();
    let mut pattern = Pattern::new(plan.name.clone(), 16, &all_ids);
    for (planned, &id) in plan.channels.iter().zip(channel_ids) {
        let mut track = match pattern.tracks.iter().position(|t| t.channel_id == id) {
            Some(i) => pattern.tracks.remove(i),
            None => ChannelPattern::new(id, 16),
        };
        for n in &planned.notes {
            let note_id = project.alloc_note_id();
            track.notes.push(PianoNote {
                id: note_id,
                pitch: n.pitch,
                start_step: n.start_step,
                duration_steps: n.duration_steps,
                velocity: n.velocity,
            });
        }
        pattern.tracks.push(track);
    }
    let bars = (pattern.effective_len_steps() as f64 / 16.0).ceil().max(1.0);
    let index = project.patterns.len();
    project.patterns.push(pattern);
    let start = project.arrangement.iter().map(|c| c.bar + c.length_bars).fold(0.0, f64::max);
    let clip_id = project.arrangement.iter().map(|c| c.id).max().unwrap_or(0) + 1;
    project.arrangement.push(ArrangementClip { id: clip_id, track: 0, bar: start, pattern: index, length_bars: bars, muted: false, offset_bars: 0.0, fade_in_bars: 0.0, fade_out_bars: 0.0 });
    // The file's changes belong to its own bars, so they only fit a song that starts with it.
    let changes = if start == 0.0 && project.time_changes.is_empty() { plan.changes.clone() } else { project.time_changes.clone() };
    project.set_tempo(plan.bpm.unwrap_or(project.bpm), changes);
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vlq(v: u64) -> Vec<u8> {
        let mut out = Vec::new();
        push_vlq(&mut out, v);
        out
    }

    #[test]
    fn variable_length_numbers_use_seven_bits_per_byte() {
        assert_eq!(vlq(0), [0x00]);
        assert_eq!(vlq(0x7f), [0x7f]);
        assert_eq!(vlq(0x80), [0x81, 0x00]);
        assert_eq!(vlq(0x3fff), [0xff, 0x7f]);
        assert_eq!(vlq(0x4000), [0x81, 0x80, 0x00]);
        for v in [0u64, 1, 127, 128, 480, 16_383, 16_384, 2_097_151, 0x0fff_ffff] {
            let bytes = vlq(v);
            assert_eq!(Reader { data: &bytes, pos: 0 }.vlq().unwrap(), v);
        }
    }

    fn song() -> Project {
        let mut p = Project::starter();
        p.arrangement = vec![ArrangementClip { id: 1, track: 0, bar: 0.0, pattern: 0, length_bars: 2.0, muted: false, offset_bars: 0.0, fade_in_bars: 0.0, fade_out_bars: 0.0 }];
        p.bpm = 128.0;
        p.name = "Test song".into();
        p
    }

    #[test]
    fn a_song_survives_export_and_parse() {
        let p = song();
        let bytes = write_song(&p).unwrap();
        assert_eq!(&bytes[..4], b"MThd");
        let file = parse(&bytes).unwrap();
        assert_eq!(file.ppq, PPQ);
        assert!((file.bpm.unwrap() - 128.0).abs() < 0.01);
        assert_eq!(file.tracks[0].name, "Test song");
        // Every note the schedule plays comes back, in the right place.
        let schedule = SongSchedule::build(&p);
        let want: usize = schedule.events.values().map(|e| e.iter().filter(|e| e.on).count()).sum();
        let got: usize = file.tracks[1..].iter().map(|t| t.notes.len()).sum();
        assert_eq!(got, want);
        assert!(file.tracks[1..].iter().all(|t| !t.name.is_empty()));
        let first_kick = file.tracks.iter().find(|t| t.name.to_lowercase().contains("kick")).expect("a kick track");
        assert_eq!(first_kick.notes[0].start_tick, 0);
        assert!(first_kick.notes.iter().all(|n| n.channel == 9), "drums go on MIDI channel 10");
        assert!(first_kick.notes.iter().all(|n| (1..=127).contains(&n.velocity) && n.length_ticks > 0));
    }

    #[test]
    fn tempo_and_signature_changes_survive_export_and_import() {
        let mut p = song();
        p.arrangement[0].length_bars = 6.0;
        let change = |id, bar, bpm, signature: Option<(u8, u8)>| TimeChange { id, bar, bpm, signature: signature.map(|(beats, unit)| Signature { beats, unit }) };
        p.time_changes = vec![
            change(1, 0.0, None, Some((3, 4))),
            change(2, 1.5, Some(90.0), None),
            change(3, 3.0, Some(150.0), Some((7, 8))),
            change(4, 50.0, Some(60.0), None),
        ];
        let file = parse(&write_song(&p).unwrap()).unwrap();
        assert!((file.bpm.unwrap() - 128.0).abs() < 0.01);
        let plan = plan_import(&file, "again");
        let near = |a: Option<f32>, b: Option<f32>| a.zip(b).map_or(a == b, |(a, b)| (a - b).abs() < 0.01);
        assert_eq!(plan.changes.len(), 3, "the one after the end stays out");
        for (got, want) in plan.changes.iter().zip(&p.time_changes) {
            assert!(got.bar == want.bar && near(got.bpm, want.bpm) && got.signature == want.signature, "{got:?}");
        }

        // They come along into an empty song, and leave one with music in it alone.
        let plan = ImportPlan { channels: vec![], ..plan };
        let mut empty = Project::blank();
        empty.arrangement.clear();
        apply_import(&mut empty, &plan, &[]).unwrap();
        assert_eq!(empty.time_changes.len(), 3);
        let mut full = song();
        apply_import(&mut full, &plan, &[]).unwrap();
        assert!(full.time_changes.is_empty());
    }

    #[test]
    fn an_empty_arrangement_cannot_be_exported() {
        let mut p = song();
        p.arrangement.clear();
        assert!(write_song(&p).unwrap_err().contains("empty"));
    }

    #[test]
    fn one_pattern_exports_on_its_own() {
        let p = song();
        let file = parse(&write_pattern(&p, 0).unwrap()).unwrap();
        assert!(file.tracks.len() > 1);
        let end = file.tracks[1..].iter().flat_map(|t| t.notes.iter()).map(|n| n.start_tick).max().unwrap();
        assert!(end < PPQ as u64 * 4, "a one-bar pattern stays inside the first bar: {end}");
        assert!(write_pattern(&p, 99).is_err());
    }

    /// A tiny hand-made file: tempo 120, one track named "Lead", C4 then E4 with running status
    /// and a note-on with velocity 0 as the note-off.
    fn tiny() -> Vec<u8> {
        let mut track = Vec::new();
        meta(&mut track, 0, 0x03, b"Lead");
        meta(&mut track, 0, 0x51, &[0x07, 0xA1, 0x20]); // 500000 us = 120 bpm
        track.extend([0x00, 0x90, 60, 100]); // C4 on
        track.extend([0x60, 60, 0]); // running status: C4 on with velocity 0 = off, 96 ticks later
        track.extend([0x00, 64, 90]); // E4 on (running status)
        track.extend([0x83, 0x00, 0x80, 64, 0]); // E4 off after 384 ticks
        meta(&mut track, 0, 0x2F, &[]);
        let mut file = Vec::new();
        file.extend(b"MThd");
        file.extend(6u32.to_be_bytes());
        file.extend([0, 0, 0, 1, 0x01, 0xE0]); // format 0, 1 track, 480 ppq
        chunk(&mut file, track);
        file
    }

    #[test]
    fn running_status_and_zero_velocity_note_offs_are_understood() {
        let file = parse(&tiny()).unwrap();
        assert_eq!(file.ppq, 480);
        assert!((file.bpm.unwrap() - 120.0).abs() < 1e-3);
        let t = &file.tracks[0];
        assert_eq!(t.name, "Lead");
        assert_eq!(
            t.notes,
            vec![
                MidiNote { start_tick: 0, length_ticks: 96, pitch: 60, velocity: 100, channel: 0 },
                MidiNote { start_tick: 96, length_ticks: 384, pitch: 64, velocity: 90, channel: 0 },
            ]
        );
    }

    #[test]
    fn broken_files_are_refused_with_a_reason() {
        assert!(parse(b"RIFFxxxx").unwrap_err().contains("not a MIDI file"));
        assert!(parse(&[]).is_err());
        let mut smpte = tiny();
        smpte[12] = 0xE7; // SMPTE division
        assert!(parse(&smpte).unwrap_err().contains("SMPTE"));
        let mut cut = tiny();
        cut.truncate(cut.len() - 6);
        // A truncated track either parses what it has or reports the cut; it never panics.
        let _ = parse(&cut);
    }

    #[test]
    fn the_plan_maps_a_melody_to_a_synth_and_gm_drums_to_drum_instruments() {
        let step = 120u64; // ticks per 16th at 480 ppq
        let drums = (0..4)
            .flat_map(|beat| {
                [
                    MidiNote { start_tick: beat * 4 * step, length_ticks: 60, pitch: 36, velocity: 110, channel: 9 },
                    MidiNote { start_tick: beat * 4 * step + 2 * step, length_ticks: 60, pitch: 42, velocity: 70, channel: 9 },
                ]
            })
            .chain([MidiNote { start_tick: 0, length_ticks: 60, pitch: 47, velocity: 90, channel: 9 }, MidiNote { start_tick: 0, length_ticks: 60, pitch: 71, velocity: 90, channel: 9 }])
            .collect();
        let file = MidiFile {
            ppq: 480,
            bpm: Some(100.0),
            tracks: vec![
                MidiTrack {
                    name: "Bass".into(),
                    notes: vec![MidiNote { start_tick: 0, length_ticks: 480, pitch: 40, velocity: 100, channel: 0 }],
                },
                MidiTrack { name: "Drums".into(), notes: drums },
            ],
            changes: Vec::new(),
        };
        let plan = plan_import(&file, "groove");
        let names: Vec<_> = plan.channels.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Bass", "Kick", "Hi-Hat", "Toms"]);
        assert_eq!(plan.channels[0].plugin_id, "org.depeche.sub-synth");
        assert_eq!(plan.channels[1].notes.len(), 4);
        assert_eq!(plan.channels[1].notes[1].start_step, 4.0);
        assert_eq!(plan.bpm, Some(100.0));
        assert_eq!(plan.bars, 1);
        assert!(plan.warnings.iter().any(|w| w.contains("1 hits")), "{:?}", plan.warnings);
    }

    #[test]
    fn every_drum_of_the_map_exists_and_takes_its_settings() {
        let mut registry = dspf_host::PluginRegistry::new();
        plugins_builtin::register_builtins(&mut registry);
        let settings = |d: &GmDrum| d.params.to_vec();
        for d in GM_DRUMS {
            let drum = registry.instantiate(d.plugin, 48_000.0).unwrap();
            for (id, value) in settings(d) {
                let p = drum.params().iter().find(|p| p.id == id).expect(d.channel);
                assert!((p.min..=p.max).contains(&value), "{} {}", d.channel, p.name);
            }
        }
        for (plugin, id, default, _) in TELLING {
            let drum = registry.instantiate(plugin, 48_000.0).unwrap();
            assert_eq!(drum.params().iter().find(|p| p.id == *id).unwrap().default_value, *default, "{plugin} {id}");
        }
    }

    #[test]
    fn a_drum_kit_comes_back_as_the_same_drums() {
        let known: Vec<u8> = GM_DRUMS.iter().map(|d| d.gm).collect();
        let notes = known.iter().enumerate().map(|(i, pitch)| MidiNote { start_tick: i as u64 * 480, length_ticks: 60, pitch: *pitch, velocity: 100, channel: 9 }).collect();
        let plan = plan_import(&MidiFile { ppq: 480, bpm: None, tracks: vec![MidiTrack { name: "Kit".into(), notes }], changes: Vec::new() }, "kit");
        assert!(plan.warnings.iter().all(|w| !w.contains("skipped")), "{:?}", plan.warnings);
        let template = Project::starter().channels.remove(0);
        for d in GM_DRUMS {
            let mut ch = Channel { name: d.channel.into(), plugin_id: d.plugin.into(), param_values: d.params.to_vec(), ..template.clone() };
            // The first entry of the map that sounds the same.
            let same = GM_DRUMS.iter().find(|o| (o.plugin, o.params, o.note) == (d.plugin, d.params, d.note)).unwrap();
            assert!(looks_like_drums(&ch), "{}", d.channel);
            assert_eq!(gm_note(&ch, d.note), same.gm, "{} {}", d.channel, d.note);
            ch.plugin_id = "a sampler".into();
            assert_eq!(gm_note(&ch, 64), 64);
        }
        let named = |name: &str| gm_note(&Channel { name: name.into(), plugin_id: "org.depeche.sampler".into(), ..template.clone() }, 60);
        assert_eq!([named("Kick"), named("Open Hat"), named("Hi-Hat"), named("Cowbell")], [36, 46, 42, 56]);
    }

    #[test]
    fn applying_a_plan_adds_a_pattern_and_places_it_after_the_song() {
        let mut p = song();
        let before_end = p.arrangement.iter().map(|c| c.bar + c.length_bars).fold(0.0, f64::max);
        let plan = ImportPlan {
            name: "groove".into(),
            bpm: Some(90.0),
            changes: vec![],
            bars: 2,
            channels: vec![PlannedChannel {
                name: "Lead".into(),
                plugin_id: "org.depeche.sub-synth".into(),
                params: vec![],
                notes: vec![
                    PlannedNote { pitch: 60, start_step: 0.0, duration_steps: 2.0, velocity: 0.8 },
                    PlannedNote { pitch: 64, start_step: 20.0, duration_steps: 4.0, velocity: 0.6 },
                ],
            }],
            warnings: vec![],
        };
        let id = p.alloc_channel_id();
        p.channels.push(Channel {
            id,
            name: "Lead".into(),
            plugin_id: "org.depeche.sub-synth".into(),
            color: [1, 2, 3],
            volume: 0.8,
            pan: 0.0,
            muted: false,
            solo: false,
            param_values: vec![],
            mixer_track: None,
            sample_path: None,
            stretch: None,
            slices: Vec::new(),
            frozen: None,
            plugin_path: None,
        });
        let idx = apply_import(&mut p, &plan, &[id]).unwrap();
        assert_eq!(p.patterns[idx].name, "groove");
        let clip = p.arrangement.last().unwrap();
        assert_eq!((clip.pattern, clip.bar), (idx, before_end));
        assert_eq!(clip.length_bars, 2.0, "the note at step 20 pushes the pattern to two bars");
        assert_eq!(p.bpm, 90.0);
        assert_eq!(p.patterns[idx].track(id).unwrap().notes.len(), 2);
        // Every channel has a track in the new pattern, and the schedule plays the imported notes.
        assert!(p.channels.iter().all(|c| p.patterns[idx].track(c.id).is_some()));
        let schedule = SongSchedule::build(&p);
        assert!(schedule.events.get(&id).is_some_and(|e| e.iter().filter(|e| e.on).count() >= 2));
        // A mismatched channel list is an error, not a panic.
        assert!(apply_import(&mut p, &plan, &[]).is_err());
    }

    #[test]
    fn import_then_export_keeps_the_notes() {
        // MIDI -> project -> MIDI: the same pitches at the same times.
        let file = parse(&tiny()).unwrap();
        let plan = plan_import(&file, "tiny");
        let mut p = song();
        p.arrangement.clear();
        p.patterns.truncate(1);
        let id = p.alloc_channel_id();
        p.channels.push(Channel {
            id,
            name: "Lead".into(),
            plugin_id: SYNTH.into(),
            color: [0, 0, 0],
            volume: 0.8,
            pan: 0.0,
            muted: false,
            solo: false,
            param_values: vec![],
            mixer_track: None,
            sample_path: None,
            stretch: None,
            slices: Vec::new(),
            frozen: None,
            plugin_path: None,
        });
        apply_import(&mut p, &plan, &[id]).unwrap();
        // Keep only the imported channel audible so the export holds just its notes.
        for c in &mut p.channels {
            c.muted = c.id != id;
        }
        let back = parse(&write_song(&p).unwrap()).unwrap();
        let lead = back.tracks.iter().find(|t| t.name == "Lead").expect("lead track");
        let got: Vec<_> = lead.notes.iter().map(|n| (n.start_tick, n.pitch)).collect();
        assert_eq!(got, vec![(0, 60), (96, 64)]);
    }
}
