//! Hardware MIDI keyboards and controllers: pick an input port and its notes play the selected
//! channel's instrument, like the computer keyboard does.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use dspf_host::{AFTERTOUCH, PITCH_BEND};
use engine::EngineCommand;
use midir::{Ignore, MidiInput, MidiInputConnection};
use serde::Serialize;
use tauri::{Emitter, Manager};

/// A MIDI message the app reacts to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MidiMsg {
    NoteOn { channel: u8, note: u8, velocity: u8 },
    NoteOff { channel: u8, note: u8 },
    /// Sustain, mod wheel and the rest of the controllers.
    Controller { channel: u8, controller: u8, value: u8 },
    /// 0..1, and 0.5 at rest.
    PitchBend { channel: u8, value: f32 },
    /// How hard the keys are held down, all together.
    Aftertouch { channel: u8, value: u8 },
}

/// Parses one raw MIDI message. Note-on with velocity 0 is a note-off.
pub fn parse(bytes: &[u8]) -> Option<MidiMsg> {
    let (&status, data) = bytes.split_first()?;
    let channel = status & 0x0f;
    match (status & 0xf0, data) {
        (0x90, [note, velocity, ..]) if *velocity > 0 => {
            Some(MidiMsg::NoteOn { channel, note: note & 0x7f, velocity: velocity & 0x7f })
        }
        (0x90, [note, _, ..]) | (0x80, [note, _, ..]) => Some(MidiMsg::NoteOff { channel, note: note & 0x7f }),
        (0xB0, [controller, value, ..]) => Some(MidiMsg::Controller { channel, controller: controller & 0x7f, value: value & 0x7f }),
        (0xE0, [low, high, ..]) => {
            let v = (*low & 0x7f) as i32 + ((*high & 0x7f) as i32) * 128 - 8192;
            // One step less upwards than downwards, but both ends are reached and the middle is exact.
            let value = if v < 0 { v as f32 / 16384.0 } else { v as f32 / 16382.0 };
            Some(MidiMsg::PitchBend { channel, value: 0.5 + value })
        }
        (0xD0, [value, ..]) => Some(MidiMsg::Aftertouch { channel, value: value & 0x7f }),
        _ => None,
    }
}

/// A knob, fader or wheel that moved, numbered as in `engine::MidiControl`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
struct Moved {
    controller: u8,
    channel: u8,
    /// 0..1
    value: f32,
}

/// `None` for the sustain pedal, which `Keys` takes care of, and for messages that aren't knobs.
fn moved(msg: MidiMsg) -> Option<Moved> {
    match msg {
        MidiMsg::Controller { controller, .. } if controller == SUSTAIN || controller >= 120 => None,
        MidiMsg::Controller { channel, controller, value } => Some(Moved { controller, channel, value: value as f32 / 127.0 }),
        MidiMsg::PitchBend { channel, value } => Some(Moved { controller: PITCH_BEND, channel, value }),
        MidiMsg::Aftertouch { channel, value } => Some(Moved { controller: AFTERTOUCH, channel, value: value as f32 / 127.0 }),
        _ => None,
    }
}

#[derive(Default)]
pub struct MidiState {
    connection: Mutex<Option<MidiInputConnection<()>>>,
    /// Channel the notes play; 0 means "the first channel".
    target: AtomicU32,
}

impl MidiState {
    pub fn set_target(&self, channel_id: u32) {
        self.target.store(channel_id, Ordering::Relaxed);
    }

    fn target(&self) -> u32 {
        self.target.load(Ordering::Relaxed)
    }
}

#[derive(Serialize, Clone)]
struct MidiActivity {
    note: u8,
    velocity: u8,
    on: bool,
    channel_id: u32,
    /// The step of the pattern that was heard when the key moved.
    step: f64,
}

/// A note to start, or with velocity 0 to stop, on a channel of the project.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Played {
    channel_id: u32,
    note: u8,
    velocity: u8,
}

const SUSTAIN: u8 = 64;

/// The keys of one keyboard and its sustain pedal, which keeps notes sounding after their keys are
/// let go. A note stops on the channel it started on, even if another one is selected since.
struct Keys {
    sounding: [Option<u32>; 128],
    pressed: [bool; 128],
    pedal: bool,
    /// The channel the pitch wheel bends at the moment.
    bent: Option<u32>,
}

impl Default for Keys {
    fn default() -> Self {
        Self { sounding: [None; 128], pressed: [false; 128], pedal: false, bent: None }
    }
}

/// The keys of the connected keyboard. When it is unplugged with keys held down, their notes end.
struct Held {
    keys: Keys,
    app: tauri::AppHandle,
}

impl Drop for Held {
    fn drop(&mut self) {
        let sounding: Vec<Played> = (0..128u8).filter_map(|n| self.keys.release(n)).collect();
        if sounding.is_empty() {
            return;
        }
        if let Ok(daw) = self.app.state::<crate::AppState>().daw.lock() {
            for Played { channel_id, note, .. } in sounding {
                daw.engine.send(EngineCommand::PreviewNoteOff { channel_id, note });
            }
        }
    }
}

impl Keys {
    /// The channel that has to go back to its pitch, because the wheel now bends another one.
    fn bend(&mut self, value: f32, channel_id: u32) -> Option<u32> {
        let left = self.bent.filter(|old| *old != channel_id);
        self.bent = (value != 0.5).then_some(channel_id);
        left
    }

    fn handle(&mut self, msg: MidiMsg, channel_id: u32) -> Vec<Played> {
        match msg {
            MidiMsg::NoteOn { note, velocity, .. } => {
                let at = note as usize;
                self.pressed[at] = true;
                // Struck again while the pedal held it: the old one ends.
                let old = self.sounding[at].replace(channel_id);
                let end = old.map(|channel_id| Played { channel_id, note, velocity: 0 });
                end.into_iter().chain([Played { channel_id, note, velocity }]).collect()
            }
            MidiMsg::NoteOff { note, .. } => {
                self.pressed[note as usize] = false;
                if self.pedal { Vec::new() } else { self.release(note).into_iter().collect() }
            }
            MidiMsg::Controller { controller: SUSTAIN, value, .. } => {
                self.pedal = value >= 64;
                if self.pedal {
                    return Vec::new();
                }
                (0..128u8).filter(|n| !self.pressed[*n as usize]).collect::<Vec<_>>().into_iter().filter_map(|n| self.release(n)).collect()
            }
            _ => Vec::new(),
        }
    }

    fn release(&mut self, note: u8) -> Option<Played> {
        self.sounding[note as usize].take().map(|channel_id| Played { channel_id, note, velocity: 0 })
    }
}

/// Names of the MIDI input ports, as the operating system lists them.
pub fn list_inputs() -> Result<Vec<String>, String> {
    let midi = MidiInput::new("Ghostnote").map_err(|e| e.to_string())?;
    Ok(midi.ports().iter().filter_map(|p| midi.port_name(p).ok()).collect())
}

/// Connects to the named port (or disconnects with `None`). Returns the name connected to.
pub fn connect(app: &tauri::AppHandle, state: &MidiState, name: Option<String>) -> Result<Option<String>, String> {
    let mut slot = state.connection.lock().map_err(|e| e.to_string())?;
    // Dropping the old connection closes the port.
    *slot = None;
    let Some(name) = name else { return Ok(None) };

    let mut midi = MidiInput::new("Ghostnote").map_err(|e| e.to_string())?;
    midi.ignore(Ignore::SysexAndTime);
    let port = midi
        .ports()
        .into_iter()
        .find(|p| midi.port_name(p).is_ok_and(|n| n == name))
        .ok_or_else(|| format!("MIDI input \"{name}\" is not connected"))?;
    let handle = app.clone();
    let mut held = Held { keys: Keys::default(), app: app.clone() };
    let connection = midi
        .connect(
            &port,
            "ghostnote-in",
            move |_stamp, bytes, _| {
                let keys = &mut held.keys;
                let Some(msg) = parse(bytes) else { return };
                let app_state = handle.state::<crate::AppState>();
                // Before waiting for anything: this is when the key was pressed.
                let step = app_state.telemetry.heard_step();
                let mut played = Vec::new();
                let moved = moved(msg);
                if let Some(m) = moved {
                    let _ = handle.emit("midi-control", m);
                }
                if let Ok(daw) = app_state.daw.lock() {
                    let target = app_state.midi.target();
                    let channels = &daw.project.channels;
                    let Some(channel) = channels.iter().find(|c| c.id == target).or(channels.first()).map(|c| c.id) else { return };
                    // What was given something else to move no longer reaches the instrument.
                    let taken = |m: &Moved| daw.project.midi_controls.iter().any(|c| (c.controller, c.channel) == (m.controller, m.channel));
                    if let Some(Moved { controller, value, .. }) = moved.filter(|m| !taken(m)) {
                        if controller == PITCH_BEND {
                            if let Some(channel_id) = keys.bend(value, channel) {
                                daw.engine.send(EngineCommand::MidiControl { channel_id, controller, value: 0.5 });
                            }
                        }
                        daw.engine.send(EngineCommand::MidiControl { channel_id: channel, controller, value });
                    }
                    played = keys.handle(msg, channel);
                    for p in &played {
                        let (channel_id, note) = (p.channel_id, p.note);
                        daw.engine.send(if p.velocity > 0 {
                            EngineCommand::PreviewNoteOn { channel_id, note, velocity: (p.velocity as f32 / 127.0).clamp(0.05, 1.0) }
                        } else {
                            EngineCommand::PreviewNoteOff { channel_id, note }
                        });
                    }
                }
                for Played { channel_id, note, velocity } in played {
                    let _ = handle.emit("midi-activity", MidiActivity { note, velocity, on: velocity > 0, channel_id, step });
                }
            },
            (),
        )
        .map_err(|e| format!("Cannot open \"{name}\": {e}"))?;
    *slot = Some(connection);
    Ok(Some(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_messages_are_parsed() {
        assert_eq!(parse(&[0x90, 60, 100]), Some(MidiMsg::NoteOn { channel: 0, note: 60, velocity: 100 }));
        assert_eq!(parse(&[0x93, 72, 1]), Some(MidiMsg::NoteOn { channel: 3, note: 72, velocity: 1 }));
        assert_eq!(parse(&[0x80, 60, 64]), Some(MidiMsg::NoteOff { channel: 0, note: 60 }));
    }

    #[test]
    fn note_on_with_zero_velocity_is_a_note_off() {
        assert_eq!(parse(&[0x90, 60, 0]), Some(MidiMsg::NoteOff { channel: 0, note: 60 }));
    }

    #[test]
    fn the_pedal_holds_notes_until_it_is_let_go() {
        let mut keys = Keys::default();
        let on = |note| MidiMsg::NoteOn { channel: 0, note, velocity: 90 };
        let off = |note| MidiMsg::NoteOff { channel: 0, note };
        let pedal = |value| MidiMsg::Controller { channel: 0, controller: 64, value };
        let p = |channel_id, note, velocity| Played { channel_id, note, velocity };
        assert_eq!(keys.handle(on(60), 7), [p(7, 60, 90)]);
        assert_eq!(keys.handle(pedal(127), 7), []);
        assert_eq!(keys.handle(off(60), 7), []);
        assert_eq!(keys.handle(on(60), 7), [p(7, 60, 0), p(7, 60, 90)], "struck again");
        assert_eq!(keys.handle(on(64), 7), [p(7, 64, 90)]);
        assert_eq!(keys.handle(off(64), 7), []);
        assert_eq!(keys.handle(pedal(0), 7), [p(7, 64, 0)], "60 is still pressed");
        assert_eq!(keys.handle(off(60), 9), [p(7, 60, 0)], "ends where it began");
        assert_eq!(keys.handle(off(60), 9), []);
    }

    #[test]
    fn controllers_and_other_messages() {
        assert_eq!(parse(&[0xB0, 64, 127]), Some(MidiMsg::Controller { channel: 0, controller: 64, value: 127 }));
        let bend = |low, high| parse(&[0xE1, low, high]);
        assert_eq!(bend(0, 64), Some(MidiMsg::PitchBend { channel: 1, value: 0.5 }));
        assert_eq!(bend(0, 0), Some(MidiMsg::PitchBend { channel: 1, value: 0.0 }));
        assert_eq!(bend(127, 127), Some(MidiMsg::PitchBend { channel: 1, value: 1.0 }));
        assert_eq!(parse(&[0xD0, 90]), Some(MidiMsg::Aftertouch { channel: 0, value: 90 }));
        assert_eq!(moved(parse(&[0xB2, 21, 127]).unwrap()), Some(Moved { controller: 21, channel: 2, value: 1.0 }));
        assert_eq!(moved(parse(&[0xB0, 64, 127]).unwrap()), None, "sustain");
        assert_eq!(moved(parse(&[0xB0, 123, 0]).unwrap()), None, "all notes off");
        let mut keys = Keys::default();
        assert_eq!([keys.bend(0.7, 1), keys.bend(0.8, 1), keys.bend(0.8, 2), keys.bend(0.5, 2), keys.bend(0.5, 3)], [None, None, Some(1), None, None]);
        assert_eq!(parse(&[0xF8]), None, "clock");
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[0x90, 60]), None, "truncated");
    }
}
