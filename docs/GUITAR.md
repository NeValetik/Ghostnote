# Ghostnote Guitar

A VST3 instrument that plays seven guitars: single-coil, humbucker and hollow-body electrics, steel
and nylon acoustics, a 12-string and a bass. No samples are used. Each string is a physical model,
picked at a point along its length and heard through pickups or a wooden body, then an amp, a cabinet
and effects.

It is an instrument, not an effect: it turns notes into guitar. To process a recorded guitar use an
amp plugin such as AIDA-X.

## Building it

```sh
cd ui && npm run build-guitar     # writes plugins/vst3/Ghostnote Guitar.vst3
```

Restart Ghostnote and it is in the Add instrument menu. The folder is a normal VST3 plugin, so other
DAWs load it too: copy it to `C:\Program Files\Common Files\VST3`. The window is Windows only for
now; elsewhere hosts show the parameters as a list.

## Playing it

- **Chords** are laid out on the strings the way a hand would play them, and strummed. Strum sets the
  time between strings, Stroke the direction.
- **Solo** mode plays one string at a time. Overlapping notes slide or hammer on; Glide sets how fast.
- **Mute soft** palm-mutes every note with a velocity below half. One pattern can then mix muted
  chugs and open chords.
- **Double** plays the part twice and spreads the takes left and right.
- **Tuning** goes from standard down to Drop A. A "Drop" tuning lowers the thickest string a whole step
  more, so that low power chords fit under one finger. Notes keep their pitch; they are played on other
  frets, and lower notes become reachable. Presets leave the tuning alone.
- The fretboard in the window is playable: click a fret or drag across the strings.
- Pitch bend covers two semitones, the mod wheel adds vibrato, the sustain pedal holds notes.
- Knobs: drag up and down, Shift for fine steps, double-click to reset.

## Working on it

`crates/guitar-vst` has the sound in `src/dsp`, the parameters in `src/params.rs`, presets in
`src/presets.rs`, the VST3 side in `src/plugin.rs` and the window in `src/ui`.

```sh
cargo test --release -p ghostnote-guitar                                   # tuning, playing, presets, no allocation
cargo run --release -p ghostnote-guitar --example render -- out            # every preset as a WAV
cargo run --release -p ghostnote-guitar --example measure                  # tuning and decay in numbers
cargo run --release -p ghostnote-guitar --example screenshot -- out        # the window as PNG files
```
