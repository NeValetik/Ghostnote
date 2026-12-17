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
    /// Sustain, mod wheel and the rest of the controllers; reported to the UI only.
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
    note: Option<u8>,
    velocity: u8,
    on: bool,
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
    let connection = midi
        .connect(
            &port,
            "ghostnote-in",
            move |_stamp, bytes, _| {
                let Some(msg) = parse(bytes) else { return };
                let app_state = handle.state::<crate::AppState>();
                let target = app_state.midi.target();
                let note_event = match msg {
                    MidiMsg::NoteOn { note, velocity, .. } => Some((note, velocity, true)),
                    MidiMsg::NoteOff { note, .. } => Some((note, 0, false)),
                    MidiMsg::Controller { .. } => None,
                };
                let Some((note, velocity, on)) = note_event else { return };
                if let Ok(daw) = app_state.daw.lock() {
                    let channel_id = if target != 0 && daw.project.channels.iter().any(|c| c.id == target) {
                        target
                    } else if let Some(c) = daw.project.channels.first() {
                        c.id
                    } else {
                        return;
                    };
                    daw.engine.send(if on {
                        EngineCommand::PreviewNoteOn { channel_id, note, velocity: (velocity as f32 / 127.0).clamp(0.05, 1.0) }
                    } else {
                        EngineCommand::PreviewNoteOff { channel_id, note }
                    });
                }
                let _ = handle.emit("midi-activity", MidiActivity { note: Some(note), velocity, on });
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
    fn controllers_and_other_messages() {
        assert_eq!(parse(&[0xB0, 64, 127]), Some(MidiMsg::Controller { channel: 0, controller: 64, value: 127 }));
        assert_eq!(parse(&[0xE0, 0, 64]), None, "pitch bend is ignored");
        assert_eq!(parse(&[0xF8]), None, "clock");
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[0x90, 60]), None, "truncated");
    }
}
