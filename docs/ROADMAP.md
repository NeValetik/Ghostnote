# Roadmap

What is being added to Ghostnote, in order. `[x]` works and was checked, `[~]` is partly there (the line
says what is missing), `[ ]` is not started.

## 1. Look and shell

- [x] Rounded look, from the app window inwards, with the compact one as a setting
- [x] Every dialog registered in one place and opened by id, at a given field (`ui/src/dialogs`)
- [x] Command search over commands, dialogs and single settings (`Ctrl`/`Cmd`+`K`)
- [x] Settings like in VS Code: search, sections, changed marks, JSON, built from one list (`ui/src/settings/settings.ts`)
- [x] Keyboard shortcuts that can be changed (`ui/src/actions/keybindings.ts`)
- [x] Moving windows by their titles in the desktop app, resizable inner panes (`ui/src/dock`)
- [x] Accent color (`ui/src/settings/accent.ts`), also on the canvases
- [ ] Color themes. The greys of the piano roll and the equalizer are still fixed
- [ ] Settings kept in a project, over the user's own
- [ ] Named window layouts to switch between
- [x] Guides: basic and advanced, with a welcome window

## 2. Trust in a project

- [x] Undo and redo for the whole project, with a list of edits to go back to
- [x] Autosave of unsaved work, and recovery after a crash or quitting without saving
- [x] User profiles on this computer, used as the author of versions
- [ ] Cloud accounts. Needs a server: sign-in, storage, privacy. `AccountProvider` is where it plugs in

## 3. Mixing

- [x] Sends
- [x] Groups
- [~] Sidechain for the built-in compressor. Tested in renders; still to be judged by ear on a real device
- [ ] Sidechain for VST plugins

## 4. Samples and audio

- [x] Sample editor: start and end, fades, reverse, loop, filter
- [x] Slicing by hits into a pattern
- [~] Time-stretch that follows the song's tempo. Renders and exports are tested; still to be judged by ear while
      playing, and timed on long files
- [x] Fades and crossfades on playlist clips
- [ ] Automation of send levels

## 5. Next

- [~] VST plugin windows on macOS and Linux. Tested with real plugins on both; plugins that draw with OpenGL
      still to be seen on a real Mac, because the test machines have no graphics hardware
- [ ] Free plugin catalogue for macOS and Linux (Windows builds only today)
- [x] Toms, cymbals and percussion, also on MIDI import
- [x] Freeze or bounce a track
- [x] Chords, arpeggiator, strum and humanize in the piano roll
- [x] Sustain pedal
- [x] MIDI learn and pitch bend
- [ ] Recording the pitch wheel and other controllers as automation
- [x] Recording MIDI into a pattern
- [x] Tempo and time-signature changes inside a song
- [x] Song markers
- [ ] Comparing two versions by ear, with a list of what differs
- [ ] Assistant in the app. `listActions` / `runAction` in `ui/src/actions/actions.ts` already give it every
      command, dialog and field as data
- [ ] CLAP plugins
- [ ] Exporting a project as one archive
