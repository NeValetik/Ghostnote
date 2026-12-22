//! Hardware MIDI keyboards and controllers: pick an input port and its notes play the selected
//! channel's instrument, like the computer keyboard does.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use engine::EngineCommand;
use midir::{Ignore, MidiInput, MidiInputConnection};
use serde::Serialize;
use tauri::{Emitter, Manager};

/// A MIDI message the app reacts to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MidiMsg {
    NoteOn { channel: u8, note: u8, velocity: u8 },
    NoteOff { channel: u8, note: u8 },
    /// Sustain, mod wheel and the rest of the controllers. Only sustain does something.
    Controller { channel: u8, controller: u8, value: u8 },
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
}

impl Default for Keys {
    fn default() -> Self {
        Self { sounding: [None; 128], pressed: [false; 128], pedal: false }
    }
}

impl Keys {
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
            MidiMsg::Controller { .. } => Vec::new(),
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
    let mut keys = Keys::default();
    let connection = midi
        .connect(
            &port,
            "ghostnote-in",
            move |_stamp, bytes, _| {
                let Some(msg) = parse(bytes) else { return };
                let app_state = handle.state::<crate::AppState>();
                // Before waiting for anything: this is when the key was pressed.
                let step = app_state.telemetry.heard_step();
                let mut played = Vec::new();
                if let Ok(daw) = app_state.daw.lock() {
                    let target = app_state.midi.target();
                    let channels = &daw.project.channels;
                    let Some(channel) = channels.iter().find(|c| c.id == target).or(channels.first()).map(|c| c.id) else { return };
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
        assert_eq!(parse(&[0xE0, 0, 64]), None, "pitch bend is ignored");
        assert_eq!(parse(&[0xF8]), None, "clock");
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[0x90, 60]), None, "truncated");
    }
}
