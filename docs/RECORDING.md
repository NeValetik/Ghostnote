# Recording and vocals

Record a voice or an instrument straight into the playlist, then tune it, clean it up and make it sit
in the song. Recording needs the desktop app; the browser demo has no microphone.

## Your first take

1. Press **Record** (or <kbd>Shift</kbd>+<kbd>R</kbd>). Ghostnote switches to the song, counts in one bar
   and records from the start of the bar the playhead is in.
2. Sing. The waveform grows on its track as you go, and the song plays along.
3. Press <kbd>Space</kbd>, **Stop** or **Record** again. The take is on the playlist, in time with the song.

A small bar then offers **Listen**, **Again** (removes the take and records once more from the same spot),
**Discard** and, by closing it, keeping the take. Nothing is lost by recording over an older take: the
part it covers moves to a free track below, muted.

Pressing Record while the song is already playing starts recording right there, without a count-in.

## Choosing the track

Without a choice, a take goes to the first empty track, and the next takes follow it there. To pick a
track yourself, press the **●** next to its name. All takes on a track go through the same mixer track,
so they share its effects.

## Settings

The small arrow next to Record opens them. They are remembered.

| Setting | What it does |
| --- | --- |
| Microphone, Input | The device, and which of its inputs. *Automatic* takes the one with sound on it. |
| Level | A live meter. Aim for the lighter part of the bar at the loudest moments; red is too loud. |
| Count-in | Off, one bar or two. **Metronome** keeps the click going while you record. |
| Hear yourself | *Direct* is your voice as it is. *With effects* is how it will sound in the song, a little later. Use headphones for both. |
| Voice effects | A ready-made chain on the take's mixer track (see below). The recording itself stays clean. |
| Repeat bars | Records the same 2, 4, 8 or 16 bars over and over. Every pass is a take; the numbers in the bar choose which one is heard. |
| Timing | Moves takes earlier or later. If they sound late, press **Measure** with the speakers on: Ghostnote plays clicks, listens to them, and sets the number itself. |

Recordings are WAV files in `Music/Ghostnote/Recordings`. Saving the project copies them into its
`.gnote` file. The tempo can't change while recording, a take can be up to ten minutes long, and takes
don't stretch when you change the tempo later.

## Voice effects

In the settings, or in an effect slot of the mixer under **Whole voice chains**:

| Chain | For |
| --- | --- |
| Clean | Clear and even, no pitch correction |
| In tune, natural | Gentle correction that keeps slides and vibrato |
| Hard tuned | The robotic pop and trap sound, with echo |
| Rock and metal | Pressed, gritty and doubled, to stand up to loud guitars |
| Wide chorus | Backing voices in the song's key around the singer |

A chain is a set of ordinary effects, so open any of them on the mixer track and turn its knobs. Chains
pick the song's key from its notes.

### The effects

- **Ghostnote Tune** corrects the pitch of one voice. Pick **Key** and **Scale**, or press **Key from the
  song**. **Speed** is the character: 0 ms snaps to each note, 100 ms and more is hard to notice.
  **Amount** sets how far it goes, **Humanize** leaves long notes and vibrato alone, **Transpose** shifts
  the melody, and **Formant** makes the voice smaller or bigger without changing the notes. The window shows the
  note being sung and the note it is moved to. Set **Voice** to the singer's range: *Low* also takes more time to listen.
- **Ghostnote Harmony** adds up to three voices, such as a 3rd above, that follow the key.
- **Vocal Strip** is a low cut, an equalizer made for voices, a compressor and some warmth in one window.
- **De-Esser** softens sharp S sounds. **Listen** plays only what it takes away.
- **Noise Gate** closes between phrases, so that the room and the headphones aren't heard.
- **Vocal Doubler** makes one take sound like two or three.

Tune and Harmony are for one voice at a time, not for chords or a finished mix. They listen for about
30 ms before they answer. In the song this is made up for, so everything stays in time; only when you
hear yourself through them do you notice it, and *Direct* avoids it.
