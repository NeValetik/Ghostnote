//! What makes one guitar different from another: tuning, string material, pickups and body.

/// How a guitar turns string motion into sound.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BodyKind {
    /// Magnetic pickups only.
    Solid,
    /// Magnetic pickups plus a little of the hollow body.
    Hollow,
    Dreadnought,
    Classical,
}

#[derive(Clone, Copy)]
pub struct Model {
    pub name: &'static str,
    pub strings: usize,
    /// MIDI note of each open string, lowest first.
    pub open: [u8; 6],
    pub frets: u8,
    pub body: BodyKind,
    /// Decay time (60 dB) of the fundamental of an open string, in seconds.
    pub ring: f32,
    /// How long the upper harmonics last: seconds at 1 kHz from friction inside the string.
    pub sheen: f32,
    /// Stiffness of each open string, which stretches its harmonics sharp.
    pub stiffness: [f32; 6],
    /// Pickup distances from the bridge as a share of the open string: bridge, neck.
    pub pickups: [f32; 2],
    /// Distance between the two coils of a humbucker (0 for a single coil), same unit.
    pub coil_gap: f32,
    /// Resonance of the pickup with its cable.
    pub pickup_hz: f32,
    pub pickup_q: f32,
    /// Two strings per course, the lower four an octave apart.
    pub doubled: bool,
    pub level: f32,
}

pub const MODELS: [Model; 7] = [
    Model {
        name: "Single-coil",
        strings: 6,
        open: [40, 45, 50, 55, 59, 64],
        frets: 22,
        body: BodyKind::Solid,
        ring: 13.0,
        sheen: 3.4,
        stiffness: [9e-5, 7e-5, 5e-5, 1.1e-4, 5e-5, 2.5e-5],
        pickups: [0.064, 0.25],
        coil_gap: 0.0,
        pickup_hz: 4600.0,
        pickup_q: 2.3,
        doubled: false,
        level: 1.0,
    },
    Model {
        name: "Humbucker",
        strings: 6,
        open: [40, 45, 50, 55, 59, 64],
        frets: 22,
        body: BodyKind::Solid,
        ring: 15.0,
        sheen: 3.0,
        stiffness: [9e-5, 7e-5, 5e-5, 1.1e-4, 5e-5, 2.5e-5],
        pickups: [0.075, 0.24],
        coil_gap: 0.029,
        pickup_hz: 3000.0,
        pickup_q: 1.6,
        doubled: false,
        level: 1.05,
    },
    Model {
        name: "Hollow-body",
        strings: 6,
        open: [40, 45, 50, 55, 59, 64],
        frets: 20,
        body: BodyKind::Hollow,
        ring: 6.5,
        sheen: 1.3,
        stiffness: [1.3e-4, 1e-4, 7e-5, 6e-5, 6e-5, 3e-5],
        pickups: [0.08, 0.235],
        coil_gap: 0.029,
        pickup_hz: 2600.0,
        pickup_q: 1.2,
        doubled: false,
        level: 1.1,
    },
    Model {
        name: "Steel acoustic",
        strings: 6,
        open: [40, 45, 50, 55, 59, 64],
        frets: 20,
        body: BodyKind::Dreadnought,
        ring: 11.0,
        sheen: 2.6,
        stiffness: [1.2e-4, 9e-5, 6e-5, 5e-5, 5e-5, 2.5e-5],
        pickups: [0.06, 0.2],
        coil_gap: 0.0,
        pickup_hz: 9000.0,
        pickup_q: 0.7,
        doubled: false,
        level: 3.6,
    },
    Model {
        name: "Nylon",
        strings: 6,
        open: [40, 45, 50, 55, 59, 64],
        frets: 19,
        body: BodyKind::Classical,
        ring: 7.5,
        sheen: 1.3,
        stiffness: [4e-5, 3e-5, 2.5e-5, 6e-5, 3.5e-5, 2e-5],
        pickups: [0.06, 0.2],
        coil_gap: 0.0,
        pickup_hz: 8000.0,
        pickup_q: 0.7,
        doubled: false,
        level: 3.3,
    },
    Model {
        name: "12-string",
        strings: 6,
        open: [40, 45, 50, 55, 59, 64],
        frets: 20,
        body: BodyKind::Dreadnought,
        ring: 10.0,
        sheen: 2.8,
        stiffness: [1.0e-4, 8e-5, 5e-5, 4e-5, 4e-5, 2.2e-5],
        pickups: [0.06, 0.2],
        coil_gap: 0.0,
        pickup_hz: 9000.0,
        pickup_q: 0.7,
        doubled: true,
        level: 2.7,
    },
    Model {
        name: "Bass",
        strings: 4,
        open: [28, 33, 38, 43, 0, 0],
        frets: 22,
        body: BodyKind::Solid,
        ring: 13.0,
        sheen: 1.5,
        stiffness: [1.6e-4, 1.2e-4, 9e-5, 7e-5, 0.0, 0.0],
        pickups: [0.1, 0.2],
        coil_gap: 0.022,
        pickup_hz: 3200.0,
        pickup_q: 1.1,
        doubled: false,
        level: 1.1,
    },
];

/// Tunings from the highest down. Every second one drops the lowest string a further whole step,
/// so that a power chord is one finger across three strings.
pub const TUNINGS: [&str; 12] =
    ["E std", "Drop D", "Eb std", "Drop C#", "D std", "Drop C", "C# std", "Drop B", "C std", "Drop A#", "B std", "Drop A"];

impl Model {
    /// The same guitar in one of the [`TUNINGS`].
    pub fn tuned(mut self, tuning: usize) -> Self {
        let tuning = tuning.min(TUNINGS.len() - 1);
        for note in &mut self.open[..self.strings] {
            *note -= (tuning / 2) as u8;
        }
        if tuning % 2 == 1 {
            self.open[0] -= 2;
        }
        self
    }

    pub fn is_acoustic(&self) -> bool {
        matches!(self.body, BodyKind::Dreadnought | BodyKind::Classical)
    }
}
