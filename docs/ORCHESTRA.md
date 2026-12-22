# Ghostnote Orchestra

A VST3 instrument that plays a symphony orchestra: 46 instruments and four ensembles made of them. No
samples are used. Every sound is calculated from how the instrument works: how its spectrum opens up
when it is played louder, the resonances of its body or bell, its breath or bow noise, and how its
bars, skins and strings ring. That makes it small and quick to load. It doesn't sound like a recording
of a real orchestra; for that you need a sample library.

| Family | Instruments |
| --- | --- |
| Strings | Violins, Violas, Cellos, Double Basses, and a solo player of each |
| Woodwinds | Piccolo, Flute, Alto Flute, Oboe, English Horn, Clarinet, Bass Clarinet, Bassoon, Contrabassoon |
| Brass | Trumpet, Cornet, French Horn, Trombone, Bass Trombone, Tuba, and sections of trumpets, horns and trombones |
| Percussion | Timpani, Bass Drum, Snare Drum, Crash Cymbals, Suspended Cymbal, Tam-tam, Triangle, Tambourine, Xylophone, Marimba, Vibraphone, Glockenspiel, Tubular Bells |
| Harp, keys and choir | Harp, Piano, Celesta, Harpsichord, Organ, Choir Women, Choir Men |
| Ensembles | Full Strings, Full Winds, Full Brass, Tutti: each note goes to the instruments that would play it |

## Building it

```sh
cd ui && npm run build-orchestra     # writes plugins/vst3/Ghostnote Orchestra.vst3
```

Restart Ghostnote and it is in the Add instrument menu. The folder is a normal VST3 plugin, so other
DAWs load it too: copy it to `C:\Program Files\Common Files\VST3`. The window is Windows only for
now; elsewhere hosts show the parameters as a list.

## Playing it

One copy of the plugin plays one instrument, so give each instrument its own channel.

- **Choose** an instrument from its family, or by its dot on the stage. The keyboard shows its range in
  white. Notes outside it play too, but a real player couldn't.
- **Loudness** changes the tone, not only the level. It comes from the velocity and the Dynamics knob,
  which can be automated. The mod wheel makes a crescendo from there.
- **Articulations**

| | Bowed, blown and sung | Struck and plucked |
| --- | --- | --- |
| Long | as long as the key is down | rings |
| Short | staccato | stopped when the key is released |
| Accent | a hard start | a harder blow |
| Swell | grows for two seconds | a roll that grows |
| Tremolo | fast bowing; flutter-tongue for winds | a roll |
| Pizzicato | plucked strings; short for the others | short |
| Muted | with a mute | damped |

- **Key switches**: the notes 0 to 6 (C-1 to F#-1), far below every instrument, choose the articulation
  in that order, so one pattern can change it. Moving the articulation yourself takes over again.
- **Legato** plays one note at a time and slides to the next while keys overlap. Glide sets how fast.
- **Looseness** is how much the players of a section differ in time and pitch.
- **Seating** spreads the instruments over the stage as an orchestra sits, **Distance** moves the back
  rows away. Turn both down for a solo.
- Drums without a pitch are at C4; other keys tune them up and down.
- Pitch bend covers two semitones and the sustain pedal holds notes.
- Knobs: drag up and down, Shift for fine steps, double-click to reset.

## Working on it

`crates/orchestra-vst` has the instruments in `src/dsp/model.rs`, as numbers, the notes in
`src/dsp/voice.rs`, the parameters in `src/params.rs`, presets in `src/presets.rs` and the window in
`src/ui`.
It needs no other plugin, neither to build nor to run.

Projects save an instrument by its place in the list, so add new ones at the end.

```sh
cargo test --release -p ghostnote-orchestra                                # tuning, dynamics, articulations, no allocation
cargo run --release -p ghostnote-orchestra --example render-orchestra -- out         # every instrument and preset as a WAV
cargo run --release -p ghostnote-orchestra --example screenshot-orchestra -- out     # the window as PNG files
```
