//! Draws the plugin's window into PNG files without a host.
//!
//! `cargo run --release -p ghostnote-guitar --example screenshot -- <output folder> [scale]`

use std::path::Path;
use std::sync::Arc;

use ghostnote_guitar::dsp::engine::StringView;
use ghostnote_guitar::plugin::{Edits, HandlerSlot};
use ghostnote_guitar::presets::PRESETS;
use ghostnote_guitar::shared::Shared;
use ghostnote_guitar::ui::Editor;
use ghostnote_guitar::ui::paint::Fonts;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(dir) = args.next() else {
        eprintln!("usage: screenshot <output folder> [scale]");
        std::process::exit(2);
    };
    let scale: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    std::fs::create_dir_all(&dir).expect("the output folder can be created");
    let mut shots: Vec<(&str, bool)> = Vec::new();
    for name in ["Clean Chime", "Crunch Rhythm", "Jazz Box", "Steel Strum", "Nylon Classical", "12-string Jangle", "Finger Bass"] {
        shots.push((name, false));
    }
    shots.push(("Steel Strum", true));
    for (name, menu) in shots {
        let shared = Arc::new(Shared::new());
        PRESETS.iter().find(|p| p.name == name).expect("a preset").apply(&shared.values);
        // An open C chord ringing.
        let mut views: [StringView; 6] = Default::default();
        for (i, (v, fret)) in views.iter_mut().zip([None, Some(3), Some(2), Some(0), Some(1), Some(0)]).enumerate() {
            *v = StringView { level: if fret.is_some() { 0.5 / (i + 1) as f32 } else { 0.0 }, fret, held: fret.is_some() };
        }
        shared.show_strings(&views);
        shared.meter[0].set(0.3);
        shared.meter[1].set(0.22);
        let Some(fonts) = Fonts::system() else {
            eprintln!("no system fonts here");
            std::process::exit(1);
        };
        let mut editor = Editor::new(Edits { shared, handler: Arc::<HandlerSlot>::default() }, fonts);
        if menu {
            editor.mouse_down(520.0, 24.0);
            editor.mouse_up();
            editor.mouse_move(540.0, 130.0, false);
        }
        editor.tick();
        let started = std::time::Instant::now();
        editor.render(scale).expect("a picture");
        let first = started.elapsed();
        let started = std::time::Instant::now();
        let pm = editor.render(scale).expect("a picture");
        let again = started.elapsed();
        let file = Path::new(&dir).join(format!("{name}{}.png", if menu { " menu" } else { "" }));
        pm.save_png(&file).expect("the picture can be saved");
        println!("{} (first {first:.1?}, then {again:.1?})", file.display());
    }
}
