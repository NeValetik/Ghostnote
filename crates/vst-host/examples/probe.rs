//! Loads a VST2/VST3 plugin, plays a short chord into it and reports the output level.
//!
//! `cargo run -p vst-host --example probe -- <path to .vst3 bundle or VST2 .dll> [...]`

use std::path::Path;

use dspf_api::{DspfEvent, DspfHostInfo};
use vst_host::VstFormat;

fn main() {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    if paths.is_empty() {
        eprintln!("usage: probe <plugin path>...");
        std::process::exit(2);
    }
    let mut failed = false;
    for p in paths {
        let path = Path::new(&p);
        let format = if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("vst3"))
        {
            VstFormat::Vst3
        } else {
            VstFormat::Vst2
        };
        let sr = 48_000.0;
        let started = std::time::Instant::now();
        let (mut plugin, info, _editor) = match vst_host::load(format, path, sr) {
            Ok(v) => v,
            Err(e) => {
                println!("FAIL {p}: {e}");
                failed = true;
                continue;
            }
        };
        let load_ms = started.elapsed().as_millis();

        let host = DspfHostInfo {
            sample_rate: sr,
            bpm: 120.0,
            is_playing: true,
        };
        let block = 512;
        let (mut l, mut r) = (vec![0.0f32; block], vec![0.0f32; block]);
        let mut peak = 0.0f32;
        for i in 0..(sr as usize / block) {
            l.fill(0.0);
            r.fill(0.0);
            let events: Vec<DspfEvent> = match i {
                0 => vec![
                    DspfEvent::note_on(0, 48, 0.9),
                    DspfEvent::note_on(0, 55, 0.9),
                    DspfEvent::note_on(0, 60, 0.9),
                ],
                60 => vec![DspfEvent::all_notes_off(0)],
                _ => Vec::new(),
            };
            plugin.process(&mut l, &mut r, &events, &host);
            peak = l.iter().chain(r.iter()).fold(peak, |m, s| m.max(s.abs()));
        }
        let first: Vec<_> = plugin
            .params()
            .iter()
            .take(4)
            .map(|p| format!("{}={:.2}", p.name, plugin.get_param(p.id)))
            .collect();
        println!(
            "{} {} | {} by {} | instrument={} | {} params [{}] | load {} ms | peak {:.3}",
            if peak > 0.001 { "OK  " } else { "MUTE" },
            format.as_str(),
            info.name,
            info.vendor,
            info.is_instrument,
            plugin.params().len(),
            first.join(", "),
            load_ms,
            peak
        );
        if peak <= 0.001 {
            failed = true;
        }
        drop(plugin);
    }
    if failed {
        std::process::exit(1);
    }
}
