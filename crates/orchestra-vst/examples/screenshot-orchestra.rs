//! Draws the plugin's window into PNG files without a host.
//!
//! `cargo run --release -p ghostnote-orchestra --example screenshot-orchestra -- <output folder> [scale]`

use std::path::Path;
use std::sync::Arc;

use ghostnote_orchestra::plugin::{Edits, HandlerSlot};
use ghostnote_orchestra::presets::PRESETS;
use ghostnote_orchestra::shared::Shared;
use ghostnote_orchestra::ui::Editor;
use ghostnote_orchestra::ui::paint::Fonts;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(dir) = args.next() else {
        eprintln!("usage: screenshot <output folder> [scale]");
        std::process::exit(2);
    };
    let scale: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    std::fs::create_dir_all(&dir).expect("the output folder can be created");
    let mut shots: Vec<(&str, bool)> = Vec::new();
    for name in ["Violins", "Oboe Solo", "Heavy Brass", "Timpani", "Harp", "Tutti"] {
        shots.push((name, false));
    }
    shots.push(("Violins", true));
    for (name, menu) in shots {
        let shared = Arc::new(Shared::new());
        PRESETS.iter().find(|p| p.name == name).expect("a preset").apply(&shared.values);
        // A C major chord sounding.
        shared.show_keys([1 << 60, 1 | 1 << 3]);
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
