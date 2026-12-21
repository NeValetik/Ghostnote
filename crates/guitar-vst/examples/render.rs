//! Renders presets to WAV files without a host, to listen to them or measure them.
//!
//! `cargo run --release -p ghostnote-guitar --example render -- <output folder> [preset name part]`

use std::path::Path;

use ghostnote_guitar::dsp::engine::{Controllers, Engine, Event, Note};
use ghostnote_guitar::params::Values;
use ghostnote_guitar::presets::{PRESETS, Preset};

const SR: f32 = 48_000.0;

/// `(beat, length in beats, velocity, notes)`
type Part = Vec<(f32, f32, f32, Vec<u8>)>;

/// Something each kind of instrument would actually play, at 100 bpm.
fn part(p: &Preset) -> Part {
    let mut out = Vec::new();
    let mut add = |t: f32, len: f32, v: f32, n: &[u8]| out.push((t, len, v, n.to_vec()));
    match (p.group, p.name) {
        ("Bass", _) => {
            for (i, n) in [28, 28, 40, 31, 33, 33, 45, 35].iter().enumerate() {
                add(i as f32 * 0.5, 0.45, if i % 2 == 0 { 0.9 } else { 0.65 }, &[*n]);
            }
        }
        (_, "Metal Chug") => {
            for i in 0..12 {
                add(i as f32 * 0.25, 0.22, 0.4, &[40, 47]);
            }
            add(3.0, 0.9, 0.95, &[43, 50, 55]);
            add(4.0, 1.9, 0.95, &[40, 47, 52]);
        }
        (_, "Singing Lead") => {
            for (t, len, n) in [(0.0, 1.1, 64), (1.0, 0.6, 67), (1.5, 0.6, 69), (2.0, 2.0, 71), (4.0, 2.0, 76)] {
                add(t, len, 0.85, &[n]);
            }
        }
        (_, "Steel Fingerpicked" | "Nylon Classical") => {
            for (i, n) in [48, 60, 55, 64, 52, 60, 55, 64, 45, 57, 52, 60, 48, 60, 52, 64].iter().enumerate() {
                add(i as f32 * 0.5, 1.8, 0.6 + 0.2 * (i % 4 == 0) as u8 as f32, &[*n]);
            }
        }
        _ => {
            add(0.0, 1.4, 0.85, &[40, 47, 52, 55, 59, 64]);
            add(1.5, 0.45, 0.6, &[52, 55, 59, 64]);
            add(2.0, 1.9, 0.8, &[43, 47, 50, 55, 59, 67]);
            add(4.0, 1.4, 0.85, &[48, 52, 55, 60, 64]);
            add(5.5, 0.45, 0.6, &[55, 60, 64]);
            add(6.0, 1.9, 0.8, &[50, 57, 62, 66]);
        }
    }
    out
}

fn render(p: &Preset) -> (Vec<f32>, Vec<f32>, f32) {
    let values = Values::default();
    p.apply(&values);
    let bpm = 100.0;
    let beat = SR * 60.0 / bpm;
    let mut events: Vec<Event> = Vec::new();
    for (t, len, velocity, notes) in part(p) {
        for note in notes {
            events.push(Event { at: (t * beat) as usize, note: Note::On { note, velocity } });
            events.push(Event { at: ((t + len) * beat) as usize, note: Note::Off { note } });
        }
    }
    events.sort_by_key(|e| e.at);
    let frames = (11.0 * beat) as usize;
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
        engine.process(&values, Controllers::default(), bpm, &block, &mut l[start..end], &mut r[start..end]);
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
        eprintln!("usage: render <output folder> [preset name part]");
        std::process::exit(2);
    };
    let filter = args.next().unwrap_or_default().to_lowercase();
    std::fs::create_dir_all(&dir)?;
    for p in PRESETS.iter().filter(|p| p.name.to_lowercase().contains(&filter)) {
        let (l, r, load) = render(p);
        let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
        let rms = (l.iter().chain(&r).map(|x| x * x).sum::<f32>() / (l.len() * 2) as f32).sqrt();
        write_wav(&Path::new(&dir).join(format!("{}.wav", p.name)), &l, &r)?;
        println!(
            "{:<20} peak {:6.1} dB   rms {:6.1} dB   {:4.1}% of one core",
            p.name,
            20.0 * peak.max(1e-6).log10(),
            20.0 * rms.max(1e-6).log10(),
            load * 100.0
        );
    }
    Ok(())
}
