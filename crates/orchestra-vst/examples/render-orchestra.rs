//! Renders instruments and presets to WAV files without a host, to listen to them or measure them.
//!
//! `cargo run --release -p ghostnote-orchestra --example render-orchestra -- <output folder> [name part]`

use std::path::Path;

use ghostnote_orchestra::dsp::engine::{Controllers, Engine, Event, Note};
use ghostnote_orchestra::dsp::model::{MODELS, Model};
use ghostnote_orchestra::params::{P, Values};
use ghostnote_orchestra::presets::PRESETS;

const SR: f32 = 48_000.0;

/// `(beat, length in beats, velocity, note)`
type Part = Vec<(f32, f32, f32, u8)>;

/// A rising phrase and a chord in the middle of the instrument's range, at 100 bpm.
fn part(m: &Model) -> Part {
    let (low, high) = (m.range.0 as i32, m.range.1 as i32);
    // The C nearest to a third of the way up.
    let root = ((low + (high - low) / 3 + 6) / 12 * 12).clamp(low, high - 12);
    let mut out = Vec::new();
    for (i, step) in [0, 4, 7, 12].into_iter().enumerate() {
        out.push((i as f32 * 0.5, 0.48, 0.45 + 0.15 * i as f32, (root + step) as u8));
    }
    out.push((2.0, 1.9, 0.9, (root + 11) as u8));
    for step in [0, 4, 7] {
        out.push((4.0, 3.0, 0.65, (root + step) as u8));
    }
    out
}

fn render(m: &Model, values: &Values) -> (Vec<f32>, Vec<f32>, f32) {
    let bpm = 100.0;
    let beat = SR * 60.0 / bpm;
    let mut events: Vec<Event> = Vec::new();
    for (t, len, velocity, note) in part(m) {
        events.push(Event { at: (t * beat) as usize, note: Note::On { note, velocity } });
        events.push(Event { at: ((t + len) * beat) as usize, note: Note::Off { note } });
    }
    events.sort_by_key(|e| e.at);
    let frames = (10.0 * beat) as usize;
    let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
    let mut engine = Engine::new(SR);
    let started = std::time::Instant::now();
    const BLOCK: usize = 512;
    for start in (0..frames).step_by(BLOCK) {
        let end = (start + BLOCK).min(frames);
        let block: Vec<Event> = events
            .iter()
            .filter(|e| (start..end).contains(&e.at))
            .map(|e| Event { at: e.at - start, note: e.note })
            .collect();
        engine.process(values, Controllers::default(), bpm, &block, &mut l[start..end], &mut r[start..end]);
    }
    let load = started.elapsed().as_secs_f32() / (frames as f32 / SR);
    (l, r, load)
}

fn write_wav(path: &Path, l: &[f32], r: &[f32]) -> std::io::Result<()> {
    let data: Vec<u8> = l
        .iter()
        .zip(r)
        .flat_map(|(a, b)| [*a, *b])
        .flat_map(|x| ((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
        .collect();
    let mut out = Vec::with_capacity(data.len() + 44);
    out.extend(b"RIFF");
    out.extend((36 + data.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 2, 0]);
    out.extend((SR as u32).to_le_bytes());
    out.extend((SR as u32 * 4).to_le_bytes());
    out.extend([4, 0, 16, 0]);
    out.extend(b"data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    std::fs::write(path, out)
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let Some(dir) = args.next() else {
        eprintln!("usage: render <output folder> [name part]");
        std::process::exit(2);
    };
    let filter = args.next().unwrap_or_default().to_lowercase();
    std::fs::create_dir_all(&dir)?;
    let sounds = (0..MODELS.len())
        .map(|i| {
            let values = Values::default();
            values.set_plain(P::Instrument, i as f32);
            (MODELS[i].name.to_string(), values)
        })
        .chain(PRESETS.iter().map(|p| {
            let values = Values::default();
            p.apply(&values);
            (format!("Preset {}", p.name), values)
        }));
    for (name, values) in sounds.filter(|(n, _)| n.to_lowercase().contains(&filter)) {
        let (l, r, load) = render(&MODELS[values.choice(P::Instrument)], &values);
        let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
        let rms = (l.iter().chain(&r).map(|x| x * x).sum::<f32>() / (l.len() * 2) as f32).sqrt();
        write_wav(&Path::new(&dir).join(format!("{name}.wav")), &l, &r)?;
        println!(
            "{name:<26} peak {:6.1} dB   rms {:6.1} dB   {:4.1}% of one core",
            20.0 * peak.max(1e-6).log10(),
            20.0 * rms.max(1e-6).log10(),
            load * 100.0
        );
    }
    Ok(())
}
