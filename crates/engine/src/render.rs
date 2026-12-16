//! Offline rendering of the arrangement, for song export.
//!
//! Mixing matches the live engine (`audio.rs`): channel pan law and volume, mixer inserts,
//! master volume and the soft limiter.

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::Path;

use dspf_api::{DspfEvent, DspfHostInfo};
use dspf_host::PluginInstance;

use crate::audio::soft_limit;
use crate::model::{MIXER_INSERTS, Project};

/// Steps (16th notes) per bar on the playlist.
pub const STEPS_PER_BAR: u32 = 16;
const BLOCK: usize = 512;
/// How long to keep rendering after the song for reverb and release tails, at most.
const MAX_TAIL_SECONDS: f32 = 8.0;
const SILENCE: f32 = 1.0e-4;

/// A fresh plugin instance for one channel, set up like the live one.
pub struct RenderChannel {
    pub channel_id: u32,
    pub plugin: Box<dyn PluginInstance>,
}

/// One active effect instance for offline rendering on a mixer insert or Master bus.
pub struct RenderFxSlot {
    pub plugin: Box<dyn PluginInstance>,
}

pub struct RenderedAudio {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub sample_rate: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct NoteEvent {
    /// Song position in steps.
    pub step: f64,
    pub on: bool,
    pub note: u8,
    pub velocity: f32,
}

/// Every note the arrangement plays, per channel, in time order. Built on the main thread and
/// shared by live song playback and export, so both play exactly the same notes.
#[derive(Debug, Clone, Default)]
pub struct SongSchedule {
    pub events: HashMap<u32, Vec<NoteEvent>>,
    /// End of the last audible clip, in steps.
    pub length_steps: f64,
}

impl SongSchedule {
    pub fn build(project: &Project) -> Self {
        Self {
            events: schedule(project),
            length_steps: song_length_steps(project),
        }
    }

    /// Index of the first event at or after `step`, for seeking.
    pub fn first_at(events: &[NoteEvent], step: f64) -> usize {
        events.partition_point(|e| e.step < step)
    }
}

/// Length of the song in steps: the end of the last clip that will be heard.
pub fn song_length_steps(project: &Project) -> f64 {
    audible_clips(project)
        .map(|c| (c.bar + c.length_bars) * STEPS_PER_BAR as f64)
        .fold(0.0, f64::max)
}

fn audible_clips(project: &Project) -> impl Iterator<Item = &crate::model::ArrangementClip> {
    project.arrangement.iter().filter(|c| {
        !c.muted
            && c.length_bars > 0.0
            && c.pattern < project.patterns.len()
            && !project.muted_tracks.contains(&c.track)
    })
}

/// Every note the song plays, per channel, sorted by time (note-offs first at equal times, so a
/// repeated note retriggers cleanly).
fn schedule(project: &Project) -> HashMap<u32, Vec<NoteEvent>> {
    let mut out: HashMap<u32, Vec<NoteEvent>> = HashMap::new();
    let swing = project.swing.clamp(0.0, 0.45) as f64;

    for clip in audible_clips(project) {
        let pattern = &project.patterns[clip.pattern];
        let len = pattern.effective_len_steps() as f64;
        let start = clip.bar.max(0.0) * STEPS_PER_BAR as f64;
        let end = start + clip.length_bars * STEPS_PER_BAR as f64;

        let mut base = start;
        while base < end {
            for track in &pattern.tracks {
                let events = out.entry(track.channel_id).or_default();
                let mut add = |on: f64, off: f64, note: u8, velocity: f32| {
                    if on >= end {
                        return;
                    }
                    events.push(NoteEvent { step: on, on: true, note, velocity });
                    events.push(NoteEvent { step: off.min(end), on: false, note, velocity: 0.0 });
                };

                for (idx, cell) in track.steps.iter().enumerate() {
                    if !cell.active || idx as f64 >= len {
                        continue;
                    }
                    let swing_offset = if idx % 2 == 1 { swing * 0.5 } else { 0.0 };
                    let on = base + idx as f64 + swing_offset;
                    add(on, on + 0.8, cell.note, cell.velocity);
                }
                for note in &track.notes {
                    let on = base + (note.start_step as f64).rem_euclid(len);
                    add(on, on + note.duration_steps.max(0.1) as f64, note.pitch, note.velocity);
                }
            }
            base += len;
        }
    }

    for events in out.values_mut() {
        events.sort_by(|a, b| a.step.total_cmp(&b.step).then(a.on.cmp(&b.on)));
    }
    out
}

/// Renders the arrangement without mixer FX (convenience wrapper for tests).
pub fn render_song(
    project: &Project,
    channels: &mut [RenderChannel],
    sample_rate: f32,
    progress: impl FnMut(f32) -> bool,
) -> Result<RenderedAudio, String> {
    let mut no_ins: Vec<Vec<RenderFxSlot>> = Vec::new();
    let mut no_master: Vec<RenderFxSlot> = Vec::new();
    render_song_with_fx(project, channels, &mut no_ins, &mut no_master, sample_rate, progress)
}

/// Renders the arrangement including stacked insert & master effects. `progress` gets 0..1 and returns `false` to cancel.
pub fn render_song_with_fx(
    project: &Project,
    channels: &mut [RenderChannel],
    insert_fx: &mut [Vec<RenderFxSlot>],
    master_fx: &mut [RenderFxSlot],
    sample_rate: f32,
    mut progress: impl FnMut(f32) -> bool,
) -> Result<RenderedAudio, String> {
    let song = SongSchedule::build(project);
    let song_steps = song.length_steps;
    if song_steps <= 0.0 {
        return Err("The arrangement is empty: place some patterns on the playlist first".into());
    }

    let bpm = project.bpm.clamp(40.0, 260.0) as f64;
    let steps_per_sample = (bpm / 60.0) * 4.0 / sample_rate as f64;
    let song_samples = (song_steps / steps_per_sample).ceil() as usize;
    let max_samples = song_samples + (MAX_TAIL_SECONDS * sample_rate) as usize;

    let notes = song.events;
    let mut cursors: HashMap<u32, usize> = HashMap::new();

    let settings: HashMap<u32, &crate::model::Channel> =
        project.channels.iter().map(|c| (c.id, c)).collect();
    let any_solo = project.channels.iter().any(|c| c.solo);
    let any_insert_solo = project.mixer.iter().any(|m| m.solo);

    for ch in channels.iter_mut() {
        ch.plugin.reset(sample_rate);
    }
    for bus in insert_fx.iter_mut() {
        for fx in bus.iter_mut() {
            fx.plugin.reset(sample_rate);
        }
    }
    for fx in master_fx.iter_mut() {
        fx.plugin.reset(sample_rate);
    }

    let host = DspfHostInfo {
        sample_rate,
        bpm: bpm as f32,
        is_playing: true,
    };

    let mut left = Vec::with_capacity(max_samples);
    let mut right = Vec::with_capacity(max_samples);
    let (mut ch_l, mut ch_r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    let (mut mix_l, mut mix_r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    let mut bus_l = vec![vec![0.0f32; BLOCK]; MIXER_INSERTS];
    let mut bus_r = vec![vec![0.0f32; BLOCK]; MIXER_INSERTS];
    let mut events: Vec<DspfEvent> = Vec::new();
    let mut last_loud = 0usize;
    let mut pos = 0usize;
    let mut released = false;

    while pos < max_samples {
        let frames = BLOCK.min(max_samples - pos);
        let block_start = pos as f64 * steps_per_sample;
        let block_end = (pos + frames) as f64 * steps_per_sample;

        mix_l[..frames].fill(0.0);
        mix_r[..frames].fill(0.0);
        let mut bus_used = [false; MIXER_INSERTS];

        for ch in channels.iter_mut() {
            events.clear();
            if let Some(list) = notes.get(&ch.channel_id) {
                let cursor = cursors.entry(ch.channel_id).or_insert(0);
                while *cursor < list.len() && list[*cursor].step < block_end {
                    let ev = list[*cursor];
                    let offset = ((ev.step - block_start).max(0.0) / steps_per_sample).floor() as usize;
                    let offset = offset.min(frames - 1) as u32;
                    events.push(if ev.on {
                        DspfEvent::note_on(offset, ev.note, ev.velocity)
                    } else {
                        DspfEvent::note_off(offset, ev.note)
                    });
                    *cursor += 1;
                }
            }
            // Make sure nothing hangs into the tail.
            if !released && pos + frames >= song_samples {
                let at = song_samples.saturating_sub(pos).min(frames - 1) as u32;
                events.push(DspfEvent::all_notes_off(at));
            }
            events.sort_by_key(|e| e.sample_offset);

            ch_l[..frames].fill(0.0);
            ch_r[..frames].fill(0.0);
            ch.plugin.process(&mut ch_l[..frames], &mut ch_r[..frames], &events, &host);

            let Some(set) = settings.get(&ch.channel_id) else { continue };
            let audible = if any_solo { set.solo } else { !set.muted };
            if !audible {
                continue;
            }
            let pan_l = ((1.0 - set.pan) * 0.5).sqrt() * set.volume;
            let pan_r = ((1.0 + set.pan) * 0.5).sqrt() * set.volume;
            let (out_l, out_r) = match set.mixer_track.map(|t| t as usize - 1) {
                Some(b) if b < MIXER_INSERTS => {
                    if !bus_used[b] {
                        bus_l[b][..frames].fill(0.0);
                        bus_r[b][..frames].fill(0.0);
                        bus_used[b] = true;
                    }
                    (&mut bus_l[b], &mut bus_r[b])
                }
                _ => (&mut mix_l, &mut mix_r),
            };
            for i in 0..frames {
                out_l[i] += ch_l[i] * pan_l;
                out_r[i] += ch_r[i] * pan_r;
            }
        }
        if pos + frames >= song_samples {
            released = true;
        }

        for b in 0..MIXER_INSERTS {
            let Some(ins) = project.mixer.get(b) else { continue };
            let audible = if any_insert_solo { ins.solo } else { !ins.muted };
            let has_fx = insert_fx.get(b).is_some_and(|v| !v.is_empty());
            if (!bus_used[b] && !has_fx) || !audible {
                continue;
            }
            if !bus_used[b] {
                bus_l[b][..frames].fill(0.0);
                bus_r[b][..frames].fill(0.0);
            }
            if let Some(slots) = insert_fx.get_mut(b) {
                for fx in slots.iter_mut() {
                    fx.plugin.process(&mut bus_l[b][..frames], &mut bus_r[b][..frames], &[], &host);
                }
            }
            let gain_l = ((1.0 - ins.pan) * 0.5).sqrt() * std::f32::consts::SQRT_2 * ins.volume;
            let gain_r = ((1.0 + ins.pan) * 0.5).sqrt() * std::f32::consts::SQRT_2 * ins.volume;
            for i in 0..frames {
                mix_l[i] += bus_l[b][i] * gain_l;
                mix_r[i] += bus_r[b][i] * gain_r;
            }
        }

        for fx in master_fx.iter_mut() {
            fx.plugin.process(&mut mix_l[..frames], &mut mix_r[..frames], &[], &host);
        }

        for i in 0..frames {
            let l = soft_limit(mix_l[i] * project.master_volume);
            let r = soft_limit(mix_r[i] * project.master_volume);
            if l.abs() > SILENCE || r.abs() > SILENCE {
                last_loud = pos + i;
            }
            left.push(l);
            right.push(r);
        }
        pos += frames;

        // Past the song: stop once the tail has been quiet for half a second.
        if pos > song_samples && pos - last_loud.max(song_samples) > (sample_rate * 0.5) as usize {
            break;
        }
        if !progress((pos.min(song_samples) as f32 / song_samples as f32).min(0.99)) {
            return Err("Export cancelled".into());
        }
    }

    // Trim the silent end (but never cut the song itself) and fade the last few ms.
    let keep = (last_loud + (sample_rate * 0.05) as usize).max(song_samples).min(left.len());
    left.truncate(keep);
    right.truncate(keep);
    let fade = ((sample_rate * 0.01) as usize).min(keep);
    for i in 0..fade {
        let g = i as f32 / fade as f32;
        left[keep - 1 - i] *= g;
        right[keep - 1 - i] *= g;
    }

    progress(1.0);
    Ok(RenderedAudio {
        left,
        right,
        sample_rate: sample_rate.round() as u32,
    })
}

/// File formats for song export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    /// PCM WAV; 16 or 24 bits integer, or 32 for 32-bit float.
    Wav { bits: u16 },
    /// Constant-bitrate MP3 (kbps: 128, 160, 192, 224, 256 or 320).
    Mp3 { kbps: u16 },
}

/// Writes the rendered song to `path` in `format`.
pub fn write_audio(path: &Path, audio: &RenderedAudio, format: ExportFormat) -> Result<(), String> {
    match format {
        ExportFormat::Wav { bits } => write_wav(path, audio, bits).map_err(|e| e.to_string()),
        ExportFormat::Mp3 { kbps } => write_mp3(path, audio, kbps),
    }
}

/// Writes stereo audio as a WAV file: 16/24-bit PCM, or 32-bit float.
pub fn write_wav(path: &Path, audio: &RenderedAudio, bits: u16) -> io::Result<()> {
    let (bits, float) = match bits {
        16 => (16u16, false),
        32 => (32, true),
        _ => (24, false),
    };
    let bytes = (bits / 8) as u32;
    let frames = audio.left.len().min(audio.right.len());
    let data_len = frames as u32 * 2 * bytes;
    let mut out = io::BufWriter::new(std::fs::File::create(path)?);
    out.write_all(b"RIFF")?;
    out.write_all(&(36 + data_len).to_le_bytes())?;
    out.write_all(b"WAVEfmt ")?;
    out.write_all(&16u32.to_le_bytes())?; // fmt chunk size
    out.write_all(&(if float { 3u16 } else { 1u16 }).to_le_bytes())?; // IEEE float or PCM
    out.write_all(&2u16.to_le_bytes())?; // stereo
    out.write_all(&audio.sample_rate.to_le_bytes())?;
    out.write_all(&(audio.sample_rate * 2 * bytes).to_le_bytes())?; // byte rate
    out.write_all(&((2 * bytes) as u16).to_le_bytes())?; // block align
    out.write_all(&bits.to_le_bytes())?;
    out.write_all(b"data")?;
    out.write_all(&data_len.to_le_bytes())?;
    for i in 0..frames {
        for s in [audio.left[i], audio.right[i]] {
            let s = s.clamp(-1.0, 1.0);
            match (bits, float) {
                (32, true) => out.write_all(&s.to_le_bytes())?,
                (16, _) => out.write_all(&((s * 32_767.0).round() as i16).to_le_bytes())?,
                _ => out.write_all(&((s * 8_388_607.0).round() as i32).to_le_bytes()[..3])?,
            }
        }
    }
    out.flush()
}

/// Writes stereo audio as a constant-bitrate MP3 (LAME).
pub fn write_mp3(path: &Path, audio: &RenderedAudio, kbps: u16) -> Result<(), String> {
    use mp3lame_encoder::{Bitrate, Builder, DualPcm, FlushNoGap, Quality};

    let bitrate = match kbps {
        0..=143 => Bitrate::Kbps128,
        144..=175 => Bitrate::Kbps160,
        176..=207 => Bitrate::Kbps192,
        208..=239 => Bitrate::Kbps224,
        240..=287 => Bitrate::Kbps256,
        _ => Bitrate::Kbps320,
    };
    let err = |e: &dyn std::fmt::Display| format!("MP3 encoder: {e}");
    let mut builder = Builder::new().ok_or("MP3 encoder: could not start LAME")?;
    builder.set_num_channels(2).map_err(|e| err(&e))?;
    builder.set_sample_rate(audio.sample_rate).map_err(|e| err(&e))?;
    builder.set_brate(bitrate).map_err(|e| err(&e))?;
    builder.set_quality(Quality::Best).map_err(|e| err(&e))?;
    let mut encoder = builder.build().map_err(|e| err(&e))?;

    let frames = audio.left.len().min(audio.right.len());
    let mut out = Vec::with_capacity(frames / 4);
    const CHUNK: usize = 8192;
    let mut start = 0;
    while start < frames {
        let end = (start + CHUNK).min(frames);
        let input = DualPcm {
            left: &audio.left[start..end],
            right: &audio.right[start..end],
        };
        out.reserve(mp3lame_encoder::max_required_buffer_size(end - start));
        encoder.encode_to_vec(input, &mut out).map_err(|e| err(&e))?;
        start = end;
    }
    out.reserve(7200);
    encoder.flush_to_vec::<FlushNoGap>(&mut out).map_err(|e| err(&e))?;
    std::fs::write(path, out).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ArrangementClip;
    use dspf_host::ParamInfo;

    /// Outputs a constant 0.5 while any note is held.
    struct Gate {
        held: usize,
    }

    impl PluginInstance for Gate {
        fn reset(&mut self, _sample_rate: f32) {
            self.held = 0;
        }
        fn params(&self) -> &[ParamInfo] {
            &[]
        }
        fn get_param(&self, _id: u32) -> f32 {
            0.0
        }
        fn set_param(&mut self, _id: u32, _value: f32) {}
        fn process(&mut self, left: &mut [f32], right: &mut [f32], events: &[DspfEvent], _host: &DspfHostInfo) {
            let mut ev = events.iter().peekable();
            for i in 0..left.len() {
                while let Some(e) = ev.peek() {
                    if e.sample_offset as usize > i {
                        break;
                    }
                    match e.kind {
                        dspf_api::DspfEventKind::NoteOn => self.held += 1,
                        dspf_api::DspfEventKind::NoteOff => self.held = self.held.saturating_sub(1),
                        dspf_api::DspfEventKind::AllNotesOff => self.held = 0,
                        _ => {}
                    }
                    ev.next();
                }
                let v = if self.held > 0 { 0.5 } else { 0.0 };
                left[i] = v;
                right[i] = v;
            }
        }
    }

    #[test]
    fn renders_only_the_arranged_bars() {
        let mut project = Project::starter();
        project.arrangement = vec![ArrangementClip {
            id: 1,
            track: 0,
            bar: 1.0,
            pattern: 0,
            length_bars: 1.0,
            muted: false,
        }];
        assert_eq!(song_length_steps(&project), 32.0);

        let sr = 48_000.0;
        let kick = project.channels[0].id;
        let mut channels = vec![RenderChannel { channel_id: kick, plugin: Box::new(Gate { held: 0 }) }];
        let audio = render_song(&project, &mut channels, sr, |_| true).expect("render");

        let bar = (60.0 / project.bpm * 4.0 * sr) as usize;
        // Bar 1 is empty; the kick's first hit lands at the start of bar 2.
        assert!(audio.left[..bar - 10].iter().all(|s| *s == 0.0));
        assert!(audio.left[bar + 100..bar + 200].iter().any(|s| *s != 0.0));
        // Nothing past the song except the fade-out tail.
        assert!(audio.left.len() <= 2 * bar + (sr * 0.06) as usize);
    }

    #[test]
    fn muted_tracks_and_empty_arrangements_render_nothing() {
        let mut project = Project::starter();
        project.muted_tracks = vec![0, 1];
        assert_eq!(song_length_steps(&project), 0.0);
        let err = render_song(&project, &mut [], 48_000.0, |_| true).err().expect("empty");
        assert!(err.contains("empty"));
    }

    #[test]
    fn wav_header_is_valid() {
        let audio = RenderedAudio {
            left: vec![0.0, 0.5, -0.5],
            right: vec![0.0, 0.25, -1.0],
            sample_rate: 44_100,
        };
        let dir = std::env::temp_dir().join(format!("depeche-wav-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.wav");
        for (bits, size) in [(16u16, 2usize), (24, 3), (32, 4)] {
            write_audio(&path, &audio, ExportFormat::Wav { bits }).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            assert_eq!(&bytes[0..4], b"RIFF");
            assert_eq!(&bytes[8..16], b"WAVEfmt ");
            assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 44_100);
            assert_eq!(u16::from_le_bytes(bytes[34..36].try_into().unwrap()), bits);
            assert_eq!(bytes.len(), 44 + 3 * 2 * size);
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn mp3_encodes_a_tone() {
        let sr = 44_100u32;
        let tone: Vec<f32> = (0..sr).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / sr as f32).sin() * 0.5).collect();
        let audio = RenderedAudio { left: tone.clone(), right: tone, sample_rate: sr };
        let dir = std::env::temp_dir().join(format!("depeche-mp3-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.mp3");
        write_audio(&path, &audio, ExportFormat::Mp3 { kbps: 192 }).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        // One second at 192 kbps is about 24 KB; frames start with an MPEG sync word.
        assert!(bytes.len() > 20_000 && bytes.len() < 30_000, "{}", bytes.len());
        assert_eq!(bytes[0], 0xFF);
        assert_eq!(bytes[1] & 0xE0, 0xE0);
        std::fs::remove_dir_all(&dir).ok();
    }
}
