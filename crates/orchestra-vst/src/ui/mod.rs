//! The plugin's window: layout, drawing and mouse handling, independent of the platform.
//! `window` puts it on screen.

pub mod paint;
pub mod stage;
#[cfg(windows)]
pub mod window;

use tiny_skia::Pixmap;

use crate::dsp::engine::Note;
use crate::dsp::model::{FAMILIES, Family, MODELS, Sound};
use crate::params::{ARTICULATION_NAMES, P, PARAMS, Range};
use crate::plugin::Edits;
use crate::presets::{GROUPS, PRESETS};
use paint::*;

/// Window size in unscaled units.
pub const WIDTH: f32 = 1040.0;
pub const HEIGHT: f32 = 586.0;
/// Top and bottom of the part that moves while notes sound.
pub const MOTION: (f32, f32) = (stage::KEYS[1], stage::KEYS[1] + stage::KEYS[3]);

const ROW: f32 = 104.0;
const KNOB_R: f32 = 19.0;
/// Knobs turn from 7 o'clock to 5 o'clock.
const A0: f32 = std::f32::consts::PI * 0.75;
const SWEEP: f32 = std::f32::consts::PI * 1.5;
const PRESET_BOX: [f32; 4] = [WIDTH * 0.5 - 130.0, 10.0, 260.0, 28.0];
const TABS_Y: f32 = 50.0;
const TABS_H: f32 = 28.0;
/// The instruments of the open family.
const GRID: [f32; 4] = [12.0, 86.0, 610.0, 148.0];
const COLUMNS: usize = 4;
const ROWS: usize = 4;
const STRIP: [f32; 4] = [12.0, 242.0, 1016.0, 28.0];

struct Panel {
    title: &'static str,
    x: f32,
    y: f32,
    w: f32,
    cells: &'static [P],
}

const R1: f32 = 358.0;
const R2: f32 = R1 + ROW + 8.0;

const PANELS: [Panel; 5] = [
    Panel { title: "Playing", x: 12.0, y: R1, w: 784.0, cells: &[
        P::Dynamics, P::Velocity, P::Attack, P::Release, P::Vibrato, P::VibratoRate, P::Noise, P::Looseness, P::Mode, P::Glide,
    ] },
    Panel { title: "Percussion", x: 804.0, y: R1, w: 224.0, cells: &[P::Hardness, P::Ring, P::TremoloRate] },
    Panel { title: "Hall", x: 12.0, y: R2, w: 428.0, cells: &[P::Seating, P::Distance, P::ReverbMix, P::ReverbSize] },
    Panel { title: "Keys", x: 448.0, y: R2, w: 130.0, cells: &[P::Keyswitches] },
    Panel { title: "Output", x: 586.0, y: R2, w: 442.0, cells: &[P::Low, P::High, P::Tune, P::Volume] },
];

/// Something the mouse can be over.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    Knob(usize),
    /// One option of a choice.
    Option(usize, usize),
    Family(usize),
    PresetMenu,
    PresetStep(i32),
    Preset(usize),
    /// Anywhere outside the open preset menu.
    MenuBackdrop,
    Key(u8),
}

/// What a press started, until the button is released.
enum Drag {
    Knob { id: usize, y: f32, value: f32 },
    Keys { note: Option<u8> },
}

pub struct Editor {
    edits: Edits,
    fonts: Fonts,
    preset: Option<usize>,
    menu: bool,
    hover: Option<Target>,
    drag: Option<Drag>,
    /// The family whose instruments are shown.
    family: usize,
    /// Layers, redrawn only when what they show changes.
    still: Option<Pixmap>,
    frame: Option<Pixmap>,
    seen: [f32; crate::params::COUNT],
    keys: [u64; 2],
    /// The articulation that sounds, which a key may have switched.
    playing: Option<usize>,
    meter: [f32; 2],
    stale: bool,
}

/// Which part of the window changed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Changed {
    Nothing,
    /// Only the keyboard and the meter.
    Motion,
    All,
}

fn inside(b: [f32; 4], x: f32, y: f32) -> bool {
    x >= b[0] && x < b[0] + b[2] && y >= b[1] && y < b[1] + b[3]
}

fn tab_box(i: usize) -> [f32; 4] {
    let w = (WIDTH - 24.0) / FAMILIES.len() as f32;
    [12.0 + w * i as f32, TABS_Y, w, TABS_H]
}

fn articulation_box(i: usize) -> [f32; 4] {
    let w = STRIP[2] / ARTICULATION_NAMES.len() as f32;
    [STRIP[0] + w * i as f32, STRIP[1], w, STRIP[3]]
}

fn members(family: usize) -> impl Iterator<Item = usize> {
    (0..MODELS.len()).filter(move |&i| MODELS[i].family == FAMILIES[family].0)
}

fn family_of(model: usize) -> usize {
    FAMILIES.iter().position(|(f, _)| *f == MODELS[model].family).unwrap_or(0)
}

/// Box of the instrument at place `i` of its family, filled column by column.
fn instrument_box(i: usize) -> [f32; 4] {
    let (w, h) = ((GRID[2] - 12.0) / COLUMNS as f32, (GRID[3] - 12.0) / ROWS as f32);
    [GRID[0] + 6.0 + w * (i / ROWS) as f32, GRID[1] + 6.0 + h * (i % ROWS) as f32, w, h]
}

fn cells() -> impl Iterator<Item = (P, [f32; 4])> {
    PANELS.iter().flat_map(|p| {
        let w = (p.w - 12.0) / p.cells.len() as f32;
        p.cells.iter().enumerate().map(move |(i, id)| (*id, [p.x + 6.0 + w * i as f32, p.y, w, ROW]))
    })
}

fn options(p: P) -> Option<&'static [&'static str]> {
    match PARAMS[p as usize].range {
        Range::Choice(names) => Some(names),
        _ => None,
    }
}

/// Boxes of a choice's options, with their label below, like a knob's.
fn option_box(cell: [f32; 4], count: usize, i: usize) -> [f32; 4] {
    let h = 17.5;
    let top = cell[1] + 47.0 - h * count as f32 * 0.5;
    [cell[0] + 6.0, top + h * i as f32, cell[2] - 12.0, h - 1.5]
}

const MENU: [f32; 4] = [WIDTH * 0.5 - 420.0, 44.0, 840.0, 336.0];

fn menu_box(i: usize) -> [f32; 4] {
    let col = GROUPS.iter().position(|g| *g == PRESETS[i].group).unwrap_or(0);
    let row = PRESETS[..i].iter().filter(|p| p.group == PRESETS[i].group).count();
    let w = (MENU[2] - 24.0) / GROUPS.len() as f32;
    [MENU[0] + 12.0 + w * col as f32, MENU[1] + 36.0 + 26.0 * row as f32, w - 6.0, 25.0]
}

impl Editor {
    pub fn new(edits: Edits, fonts: Fonts) -> Self {
        let preset = PRESETS.iter().position(|p| p.matches(&edits.shared.values));
        let family = family_of(edits.shared.values.choice(P::Instrument));
        Self {
            edits,
            fonts,
            preset,
            menu: false,
            hover: None,
            drag: None,
            family,
            still: None,
            frame: None,
            seen: [f32::NAN; crate::params::COUNT],
            keys: [0; 2],
            playing: None,
            meter: [0.0; 2],
            stale: true,
        }
    }

    fn value(&self, id: usize) -> f32 {
        self.edits.shared.values.get(id)
    }

    fn instrument(&self) -> usize {
        self.edits.shared.values.choice(P::Instrument).min(MODELS.len() - 1)
    }

    fn articulation(&self) -> usize {
        self.playing.unwrap_or_else(|| self.edits.shared.values.choice(P::Articulation))
    }

    /// Whether a control does anything with the current instrument.
    fn live(&self, p: P) -> bool {
        let v = &self.edits.shared.values;
        let model = &MODELS[self.instrument()];
        let mixed = matches!(model.sound, Sound::Zones(_));
        let plucked = ARTICULATION_NAMES[self.articulation()] == "Pizzicato" && model.family == Family::Strings;
        let held = (model.is_held() || mixed) && !plucked;
        let rolls = matches!(ARTICULATION_NAMES[self.articulation()], "Tremolo" | "Swell");
        match p {
            P::Vibrato | P::Attack | P::Mode => held,
            P::VibratoRate => held && v.plain(P::Vibrato) > 0.0,
            P::Glide => held && v.choice(P::Mode) == 1,
            P::Hardness | P::Ring => !held || mixed,
            P::TremoloRate => rolls,
            P::ReverbSize => v.plain(P::ReverbMix) > 0.0,
            _ => true,
        }
    }

    pub fn target(&self, x: f32, y: f32) -> Option<Target> {
        if self.menu {
            return Some(match (0..PRESETS.len()).find(|&i| inside(menu_box(i), x, y)) {
                Some(i) => Target::Preset(i),
                None => Target::MenuBackdrop,
            });
        }
        let [bx, by, bw, bh] = PRESET_BOX;
        if inside([bx, by, 28.0, bh], x, y) {
            return Some(Target::PresetStep(-1));
        }
        if inside([bx + bw - 28.0, by, 28.0, bh], x, y) {
            return Some(Target::PresetStep(1));
        }
        if inside(PRESET_BOX, x, y) {
            return Some(Target::PresetMenu);
        }
        if let Some(i) = (0..FAMILIES.len()).find(|&i| inside(tab_box(i), x, y)) {
            return Some(Target::Family(i));
        }
        if let Some((_, m)) = members(self.family).enumerate().find(|(i, _)| inside(instrument_box(*i), x, y)) {
            return Some(Target::Option(P::Instrument as usize, m));
        }
        if let Some(m) = stage::seat_at(self.family, x, y) {
            return Some(Target::Option(P::Instrument as usize, m));
        }
        if let Some(i) = (0..ARTICULATION_NAMES.len()).find(|&i| inside(articulation_box(i), x, y)) {
            return Some(Target::Option(P::Articulation as usize, i));
        }
        if let Some(n) = stage::key_at(x, y) {
            return Some(Target::Key(n));
        }
        let (p, cell) = cells().find(|(_, c)| inside(*c, x, y))?;
        let id = p as usize;
        match options(p) {
            None => (y > cell[1] + 18.0).then_some(Target::Knob(id)),
            Some(names) => (0..names.len()).find(|&i| inside(option_box(cell, names.len(), i), x, y)).map(|i| Target::Option(id, i)),
        }
    }

    pub fn mouse_down(&mut self, x: f32, y: f32) {
        self.stale = true;
        let target = self.target(x, y);
        self.hover = target;
        match target {
            Some(Target::Knob(id)) => {
                self.edits.begin(id);
                self.drag = Some(Drag::Knob { id, y, value: self.value(id) });
            }
            Some(Target::Option(id, i)) => self.edits.once(id, PARAMS[id].normalized(i as f32)),
            Some(Target::Family(i)) => self.family = i,
            Some(Target::PresetMenu) => self.menu = true,
            Some(Target::MenuBackdrop) => self.menu = false,
            Some(Target::PresetStep(d)) => {
                let n = PRESETS.len() as i32;
                let next = self.preset.map_or(if d > 0 { 0 } else { n - 1 }, |p| (p as i32 + d).rem_euclid(n));
                self.load(next as usize);
            }
            Some(Target::Preset(i)) => {
                self.menu = false;
                self.load(i);
            }
            Some(Target::Key(_)) => {
                self.drag = Some(Drag::Keys { note: None });
                self.press(target);
            }
            None => {}
        }
    }

    pub fn mouse_move(&mut self, x: f32, y: f32, fine: bool) {
        match &mut self.drag {
            Some(Drag::Knob { id, y: from, value }) => {
                let travel = if fine { 900.0 } else { 190.0 };
                *value = (*value + (*from - y) / travel).clamp(0.0, 1.0);
                *from = y;
                let (id, value) = (*id, *value);
                self.edits.set(id, value);
            }
            Some(Drag::Keys { .. }) => {
                let target = self.target(x, y);
                self.press(target);
            }
            None => {
                let target = self.target(x, y);
                if target != self.hover {
                    // Keys are drawn by themselves, the rest with the panels.
                    let quiet = |t: Option<Target>| matches!(t, None | Some(Target::Key(_)));
                    self.stale |= !(quiet(target) && quiet(self.hover));
                    self.hover = target;
                }
            }
        }
    }

    pub fn mouse_up(&mut self) {
        match self.drag.take() {
            Some(Drag::Knob { id, .. }) => self.edits.end(id),
            Some(Drag::Keys { note: Some(note) }) => self.edits.shared.from_window.push(Note::Off { note }),
            _ => {}
        }
        self.stale = true;
    }

    pub fn mouse_leave(&mut self) {
        if self.drag.is_none() && self.hover.is_some() {
            self.hover = None;
            self.stale = true;
        }
    }

    pub fn double_click(&mut self, x: f32, y: f32) {
        match self.target(x, y) {
            Some(Target::Knob(id)) => {
                self.edits.once(id, PARAMS[id].default_normalized());
                self.stale = true;
            }
            // Fast clicking on anything else is just clicking.
            _ => self.mouse_down(x, y),
        }
    }

    /// `notches` of the wheel, positive away from the user. Returns whether it did anything.
    pub fn wheel(&mut self, x: f32, y: f32, notches: f32, fine: bool) -> bool {
        if self.drag.is_some() || self.menu {
            return self.menu;
        }
        let Some((p, _)) = cells().find(|(_, c)| inside(*c, x, y)) else { return false };
        match options(p) {
            Some(_) => self.nudge(p as usize, -notches),
            None => {
                let step = if fine { 0.005 } else { 0.03 };
                self.edits.once(p as usize, (self.value(p as usize) + notches * step).clamp(0.0, 1.0));
            }
        }
        true
    }

    fn nudge(&mut self, id: usize, by: f32) {
        let p = &PARAMS[id];
        let next = (p.plain(self.value(id)) + by.signum()).clamp(0.0, p.steps() as f32);
        self.edits.once(id, p.normalized(next));
    }

    fn load(&mut self, i: usize) {
        for (id, v) in PRESETS[i].values() {
            if let Some(v) = v.filter(|v| (v - self.value(id)).abs() > 1e-6) {
                self.edits.once(id, v);
            }
        }
        self.preset = Some(i);
        self.family = family_of(self.instrument());
    }

    /// Moves the finger that holds a key down to another one.
    fn press(&mut self, target: Option<Target>) {
        let next = match target {
            Some(Target::Key(n)) => Some(n),
            _ => None,
        };
        let Some(Drag::Keys { note }) = &mut self.drag else { return };
        if next.is_none() || next == *note {
            return;
        }
        let queue = &self.edits.shared.from_window;
        // The new one first, so that legato slides.
        if let Some(n) = next {
            queue.push(Note::On { note: n, velocity: 0.75 });
        }
        if let Some(n) = note.take() {
            queue.push(Note::Off { note: n });
        }
        *note = next;
        self.hover = target;
    }

    /// Advances animations and reports what has to be redrawn. Call it about 60 times a second.
    pub fn tick(&mut self) -> Changed {
        let shared = &self.edits.shared;
        let mut all = self.stale;
        for (i, seen) in self.seen.iter_mut().enumerate() {
            let v = shared.values.get(i);
            // The host may move parameters too (automation, a loaded project).
            if v != *seen {
                if i == P::Instrument as usize && !seen.is_nan() {
                    self.family = family_of(shared.values.choice(P::Instrument).min(MODELS.len() - 1));
                }
                *seen = v;
                all = true;
            }
        }
        if all && self.preset.is_none() {
            self.preset = PRESETS.iter().position(|p| p.matches(&shared.values));
        }
        let playing = shared.articulation();
        all |= playing != self.playing;
        self.playing = playing;
        let keys = shared.keys();
        let meter = [shared.meter[0].get(), shared.meter[1].get()];
        let moving = keys != self.keys;
        let level = meter.iter().zip(&self.meter).any(|(a, b)| (a - b).abs() > 1e-4);
        let hover = matches!(self.hover, Some(Target::Key(_)));
        self.keys = keys;
        self.meter = meter;
        self.stale = all;
        if all {
            Changed::All
        } else if moving || level || hover {
            Changed::Motion
        } else {
            Changed::Nothing
        }
    }

    /// Draws the window at `scale` and returns it.
    pub fn render(&mut self, scale: f32) -> Option<&Pixmap> {
        let (w, h) = ((WIDTH * scale).round() as u32, (HEIGHT * scale).round() as u32);
        if self.still.as_ref().is_none_or(|p| (p.width(), p.height()) != (w, h)) {
            self.still = Some(Pixmap::new(w, h)?);
            self.frame = Some(Pixmap::new(w, h)?);
            self.stale = true;
        }
        if self.stale {
            let mut still = self.still.take()?;
            still.fill(theme::BG.color());
            self.panels(&mut Canvas { pm: &mut still, scale, fonts: &self.fonts });
            self.still = Some(still);
            self.stale = false;
        }
        let mut frame = self.frame.take()?;
        frame.data_mut().copy_from_slice(self.still.as_ref()?.data());
        let mut c = Canvas { pm: &mut frame, scale, fonts: &self.fonts };
        let hover = match self.hover {
            Some(Target::Key(n)) if !self.menu => Some(n),
            _ => None,
        };
        stage::draw_keys(&mut c, MODELS[self.instrument()].range, self.keys, hover);
        self.draw_meter(&mut c);
        if self.menu {
            self.draw_menu(&mut c);
        }
        self.frame = Some(frame);
        self.frame.as_ref()
    }

    fn panels(&self, c: &mut Canvas) {
        self.header(c);
        self.tabs(c);
        self.instruments(c);
        let hot = match self.hover {
            Some(Target::Option(id, m)) if id == P::Instrument as usize => Some(m),
            _ => None,
        };
        stage::draw(c, self.family, self.instrument(), hot);
        self.articulations(c);
        for p in &PANELS {
            c.round(p.x, p.y, p.w, ROW, 9.0, theme::PANEL);
            c.outline(p.x + 0.5, p.y + 0.5, p.w - 1.0, ROW - 1.0, 9.0, 1.0, Ink(255, 255, 255, 0.045));
            c.text(p.x + 12.0, p.y + 13.0, 10.5, true, Align::Left, theme::TEXT_SUB, p.title);
        }
        for (p, cell) in cells() {
            let id = p as usize;
            match options(p) {
                None => self.knob(c, p, cell),
                Some(names) => {
                    let live = self.live(p);
                    let now = PARAMS[id].plain(self.value(id)) as usize;
                    let mid = cell[0] + cell[2] * 0.5;
                    let ink = if live { theme::TEXT } else { theme::TEXT_DIM };
                    c.text(mid, cell[1] + 82.0, 11.0, false, Align::Center, ink, PARAMS[id].label);
                    for (i, name) in names.iter().enumerate() {
                        let [x, y, w, h] = option_box(cell, names.len(), i);
                        let hot = self.hover == Some(Target::Option(id, i));
                        if i == now {
                            c.round(x, y, w, h, 4.5, Ink(255, 255, 255, 0.13));
                        } else if hot {
                            c.round(x, y, w, h, 4.5, Ink(255, 255, 255, 0.05));
                        }
                        let ink = if i == now && live { theme::TEXT_HI } else if hot { theme::TEXT } else { theme::TEXT_DIM };
                        c.text(x + w * 0.5, y + h * 0.5, 11.0, i == now, Align::Center, ink, name);
                    }
                }
            }
        }
    }

    fn header(&self, c: &mut Canvas) {
        let w = c.text(16.0, 24.0, 15.0, true, Align::Left, theme::TEXT_HI, "Orchestra");
        c.text(16.0 + w + 8.0, 25.0, 11.5, false, Align::Left, theme::TEXT_DIM, "Ghostnote");
        let [x, y, w, h] = PRESET_BOX;
        let hot = matches!(self.hover, Some(Target::PresetMenu));
        c.round(x, y, w, h, 8.0, if hot || self.menu { theme::RAISED.mix(Ink::hex(0xffffff), 0.05) } else { theme::RAISED });
        for (d, cx) in [(-1, x + 14.0), (1, x + w - 14.0)] {
            let ink = if self.hover == Some(Target::PresetStep(d)) { theme::TEXT_HI } else { theme::TEXT_SUB };
            let (cy, s) = (y + h * 0.5, d as f32 * 2.5);
            c.line(cx - s, cy - 4.5, cx + s, cy, 1.6, ink);
            c.line(cx + s, cy, cx - s, cy + 4.5, 1.6, ink);
        }
        let mid = x + w * 0.5;
        match self.preset {
            Some(i) => {
                let edited = !PRESETS[i].matches(&self.edits.shared.values);
                let name = if edited { format!("{} (edited)", PRESETS[i].name) } else { PRESETS[i].name.to_string() };
                c.text(mid, y + h * 0.5, 12.5, true, Align::Center, theme::TEXT_HI, &name);
            }
            None => {
                c.text(mid, y + h * 0.5, 12.5, false, Align::Center, theme::TEXT, "Choose a preset");
            }
        }
    }

    /// A name that can be chosen, one of several.
    fn choice(&self, c: &mut Canvas, [x, y, w, h]: [f32; 4], target: Target, now: bool, text: &str) {
        let hot = self.hover == Some(target);
        if now {
            c.round(x + 2.0, y, w - 4.0, h, 7.0, Ink(255, 255, 255, 0.12));
        } else if hot {
            c.round(x + 2.0, y, w - 4.0, h, 7.0, Ink(255, 255, 255, 0.05));
        }
        let ink = if now { theme::TEXT_HI } else if hot { theme::TEXT } else { theme::TEXT_SUB };
        c.text(x + w * 0.5, y + h * 0.5, 12.0, now, Align::Center, ink, text);
    }

    fn tabs(&self, c: &mut Canvas) {
        for (i, (_, name)) in FAMILIES.iter().enumerate() {
            self.choice(c, tab_box(i), Target::Family(i), i == self.family, name);
        }
    }

    fn instruments(&self, c: &mut Canvas) {
        let [x, y, w, h] = GRID;
        c.round(x, y, w, h, 9.0, theme::PANEL);
        c.outline(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 9.0, 1.0, Ink(255, 255, 255, 0.045));
        for (i, m) in members(self.family).enumerate() {
            let [x, y, w, h] = instrument_box(i);
            let target = Target::Option(P::Instrument as usize, m);
            self.choice(c, [x, y + 2.0, w, h - 4.0], target, m == self.instrument(), MODELS[m].name);
        }
    }

    fn articulations(&self, c: &mut Canvas) {
        let [x, y, w, h] = STRIP;
        c.round(x, y, w, h, 9.0, theme::PANEL);
        for (i, name) in ARTICULATION_NAMES.iter().enumerate() {
            let [x, y, w, h] = articulation_box(i);
            let target = Target::Option(P::Articulation as usize, i);
            self.choice(c, [x, y + 2.0, w, h - 4.0], target, i == self.articulation(), name);
        }
    }

    fn busy(&self, id: usize) -> (bool, bool) {
        let dragged = matches!(self.drag, Some(Drag::Knob { id: d, .. }) if d == id);
        (self.hover == Some(Target::Knob(id)) || dragged, dragged)
    }

    fn knob(&self, c: &mut Canvas, p: P, cell: [f32; 4]) {
        let id = p as usize;
        let v = self.value(id);
        let live = self.live(p);
        let (hot, dragged) = self.busy(id);
        let (x, y) = (cell[0] + cell[2] * 0.5, cell[1] + 47.0);
        let dim = if live { 1.0 } else { 0.35 };
        c.arc(x, y, KNOB_R, A0, A0 + SWEEP, 3.0, theme::TRACK.alpha(dim));
        // Values that can go both ways are drawn from their middle.
        let zero = match PARAMS[id].range {
            Range::Linear(lo, hi) if lo < 0.0 => -lo / (hi - lo),
            // These scale what the instrument does by itself.
            _ if PARAMS[id].default == 100.0 => PARAMS[id].default_normalized(),
            _ if p == P::Dynamics => 0.5,
            _ => 0.0,
        };
        let (a, b) = (zero.min(v), zero.max(v));
        if b - a > 0.004 {
            let ink = if dragged { theme::ACCENT_HI } else { theme::ACCENT };
            let ink = if live { ink } else { theme::TEXT_DIM.alpha(0.5) };
            c.arc(x, y, KNOB_R, A0 + SWEEP * a, A0 + SWEEP * b, 3.0, ink);
        }
        let cap = if hot { theme::BG.mix(Ink::hex(0xffffff), 0.24) } else { theme::RAISED.mix(Ink::hex(0xffffff), 0.05) };
        c.circle(x, y + 1.0, KNOB_R - 5.0, Ink(0, 0, 0, 0.35));
        c.circle(x, y, KNOB_R - 5.0, cap.alpha(if live { 1.0 } else { 0.6 }));
        let angle = A0 + SWEEP * v;
        let (s, k) = angle.sin_cos();
        c.line(x + k * 6.0, y + s * 6.0, x + k * 12.0, y + s * 12.0, 2.0, theme::TEXT_HI.alpha(dim));
        let label = cell[1] + 82.0;
        if hot {
            c.text(x, label, 11.0, true, Align::Center, theme::TEXT_HI, &PARAMS[id].text(v));
        } else {
            let ink = if live { theme::TEXT } else { theme::TEXT_DIM };
            c.text(x, label, 11.0, false, Align::Center, ink, PARAMS[id].label);
        }
    }

    fn draw_meter(&self, c: &mut Canvas) {
        let (x, w) = (WIDTH - 176.0, 160.0);
        for (i, level) in self.meter.iter().enumerate() {
            let y = 18.0 + i as f32 * 7.0;
            c.round(x, y, w, 4.0, 2.0, theme::RAISED);
            let db = 20.0 * level.max(1e-5).log10();
            let t = ((db + 54.0) / 54.0).clamp(0.0, 1.0);
            if t > 0.015 {
                c.round(x, y, w * t, 4.0, 2.0, if db > -1.0 { Ink::hex(0xc97a74) } else { theme::ACCENT });
            }
        }
    }

    fn draw_menu(&self, c: &mut Canvas) {
        c.rect(0.0, 44.0, WIDTH, HEIGHT - 44.0, Ink(0, 0, 0, 0.45));
        let [x, y, w, h] = MENU;
        c.round(x, y + 6.0, w, h, 12.0, Ink(0, 0, 0, 0.35));
        c.round(x, y, w, h, 10.0, Ink::hex(0x232323));
        c.outline(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 10.0, 1.0, theme::LINE);
        let col = (w - 24.0) / GROUPS.len() as f32;
        for (i, title) in GROUPS.iter().enumerate() {
            c.text(x + 22.0 + col * i as f32, y + 20.0, 11.0, true, Align::Left, theme::TEXT_SUB, title);
        }
        for (i, p) in PRESETS.iter().enumerate() {
            let [bx, by, bw, bh] = menu_box(i);
            let (hot, now) = (self.hover == Some(Target::Preset(i)), self.preset == Some(i));
            if hot || now {
                c.round(bx, by, bw, bh, 5.0, Ink(255, 255, 255, if hot { 0.12 } else { 0.06 }));
            }
            let ink = if hot || now { theme::TEXT_HI } else { theme::TEXT };
            c.text(bx + 10.0, by + bh * 0.5, 12.5, now, Align::Left, ink, p.name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_parameter_has_exactly_one_control() {
        let mut seen = vec![0; PARAMS.len()];
        for (p, cell) in cells() {
            seen[p as usize] += 1;
            assert!(cell[0] >= 0.0 && cell[0] + cell[2] <= WIDTH && cell[1] + cell[3] <= HEIGHT);
        }
        seen[P::Instrument as usize] += 1; // the list
        seen[P::Articulation as usize] += 1; // the strip
        for (n, p) in seen.iter().zip(&PARAMS) {
            assert_eq!(*n, 1, "{}", p.name);
        }
    }

    #[test]
    fn every_instrument_can_be_clicked() {
        let mut shown = 0;
        for f in 0..FAMILIES.len() {
            assert!(members(f).count() <= COLUMNS * ROWS, "{} has no room", FAMILIES[f].1);
            shown += members(f).count();
        }
        assert_eq!(shown, MODELS.len());
    }

    #[test]
    fn the_preset_menu_holds_every_preset() {
        for i in 0..PRESETS.len() {
            let [x, y, w, h] = menu_box(i);
            assert!(x >= MENU[0] && x + w <= MENU[0] + MENU[2], "{}", PRESETS[i].name);
            assert!(y + h <= MENU[1] + MENU[3], "{}", PRESETS[i].name);
            for j in 0..i {
                assert_ne!(menu_box(j), [x, y, w, h]);
            }
        }
    }
}
