# Changelog

## [Unreleased]

### Added

- Ghostnote Orchestra, a VST3 instrument with 46 instruments of a symphony orchestra and four ensembles: strings, woodwinds, brass, percussion, harp, keys and choir. Nothing is sampled. It has long, short, accented, swelling, tremolo, plucked and muted notes, a stage and a hall, 36 presets and a playable keyboard. Build it with `npm run build-orchestra` (see `docs/ORCHESTRA.md`).
- Projects keep everything a VST is set to, also what was only changed in its own window. The same settings come back after a crash, in versions, and in renders from the command line.
- Diagnostics (Help > Diagnostics): how much of the time each plugin takes, how often the sound broke up, plugins that failed and why, and a report to attach to a bug. Nothing is sent anywhere.
- A VST is tried out in a separate process before it is loaded for the first time. One that crashes or hangs there is blocked, until you allow it.
- After a crash Ghostnote says which plugin did it, if that is known, blocks it, and offers to start in safe mode: projects open without their VSTs and keep their settings. `--safe-mode` starts that way too.
- A log file, for when something went wrong.
- VST2 and VST3 plugins open their own window on macOS and Linux, as they do on Windows. The windows stay above Ghostnote, and the note keys of the computer keyboard play through them. On Linux they need X11, or XWayland on Wayland.

### Changed

- The command search (Ctrl+K) finds VST instruments and adds them, also by what they play.
- The status bar says when a plugin can't be loaded, stopped working or the computer can't keep up.
- A MIDI keyboard that was unplugged connects again by itself.

### Fixed

- A plugin that puts out broken sound no longer silences or blasts the whole mix: it is switched off, and named.
- An error in one panel or window no longer blanks all of Ghostnote.
- Big projects no longer lose channels or effects when many are sent to the audio engine at once.
- Replacing a plugin by one that can't be loaded keeps the old one, with its window.
- VST2 plugins are found on macOS.
- On macOS and Linux, VST3 plugins are started the way the format asks for. Some couldn't find their pictures and fonts without it.
- VST3 plugins with a dot in their name ("Synth 1.5") are found on Windows and Linux, and renamed ones on macOS.

## [1.2.0]

### Added

- Exports run in the background: keep working, playing and editing while the song or its stems render. The status bar shows how far it is, a notice says when the file is ready and opens its folder, and a short sound tells you too (Settings > Export). The file gets the song as it was when the export started. If you quit meanwhile, Ghostnote asks first.
- The whole song in small above the playlist, in place of the scrollbar below it: its notes in grey, the selected pattern brighter, the playhead, and a box around the part in view. Drag the box to scroll, drag its sides to zoom, or click anywhere to go there. The arrows beside it, and Shift+wheel, go on past the end of the song, so you can place something far from the rest.
- The playhead leaves a trail of light while it plays, in the playlist and the piano roll. Turn it off in Settings > Playlist.
- Drag along the bar numbers of the playlist to move the playhead exactly to the mouse. Hold Shift to snap to bars.
- Drag with the right mouse button over the bar numbers, or over the small song above them, to mark a part of the song: it plays over and over. Drag its edges to make it longer or shorter, and right-click to clear it.

### Fixed

- Cancelling an export over an existing file, or one that fails, no longer deletes that file.
- The minimize, maximize and close buttons are always in the window. In 1.1.0 the title bar was too long for many window widths, the first one included, and the close button was cut off.
- The knob in a narrow channel rack no longer covers the pattern's name.
- Zooming the playlist is much smoother in songs with many notes or long automation curves.
- Waveforms no longer disappear when the display driver restarts.

## [1.1.0]

### Added

- Agents: let Claude Code, or another assistant that speaks MCP, work in the open project. Each change is a named step you can undo. Off until you allow it, in Help > Agents. See `docs/AGENTS_IN_APP.md`.
- Plugins installed for one user only are found too (`~/Library/Audio/Plug-Ins`, `%LOCALAPPDATA%\Programs\Common\VST3`, `~/.vst3`, `~/.vst`).
- Undo and redo for the whole project (Ctrl/Cmd+Z, Ctrl/Cmd+Shift+Z). The Edit history panel lists every edit by name; click one to go back to it.
- Unsaved work is copied every few seconds, away from your project file. After a crash, or after quitting without saving, Ghostnote offers it back at the next start.
- Search commands, windows and single settings with Ctrl/Cmd+K, and open them right at the field you need. In English and Russian: exports, patterns, the selected channel, audio output, MIDI input and recording settings are there too.
- A Settings window with a search, sections, marks on what you changed, a reset for each setting, and all of it as JSON to copy to another computer. New ones: zoom, browser side, status bar, reopening the last project, following the playhead, and hearing sounds and notes as you click them.
- Change any keyboard shortcut in Help > Keyboard shortcuts. It warns when the keys are taken.
- Open piano rolls can be reordered by dragging their tabs. Drag the borders of the mixer's effects and the playlist's pattern list. Double-click a title bar to fill the workspace with that window.
- A rounded look. The compact, square one is in Settings.
- Three more drum instruments: Studio Tom, Studio Cymbal and Percussion (rimshot, cowbell, wood block, shaker, tambourine, conga, triangle). They follow the pitch of the note, so one tom plays a whole fill.
- MIDI files keep their toms, cymbals, open hats and percussion when imported, and exported drums use the General MIDI notes, so other programs play the right ones.
- A project can have 128 patterns instead of 8.
- Record notes into the pattern with Shift+N, from a MIDI keyboard or the computer keyboard. Recording starts with the first note and goes round after round; notes snap to the grid you choose, and the pattern can loop over 2, 4 or 8 bars meanwhile (Settings > Keyboard). The sustain pedal works.
- Give the knobs and faders of a MIDI controller something to move: right-click a knob or fader on screen, choose Learn MIDI control, and move the one on the controller. All of them are listed in the MIDI controls window. They are saved in the project.
- The pitch wheel bends the built-in synths, strings and samplers by up to two semitones. VST plugins get the pitch wheel, the mod wheel, aftertouch and the other controllers, and do with them what they are made for.
- Freeze an instrument from its right-click menu, or by searching for "freeze": a recording of it plays in the song, and the plugin is closed, so heavy projects run lighter. Fader, pan, mixer track and effects stay adjustable, and the tempo too. Unfreeze it to change its notes or sound.
- Note tools in the piano roll: turn notes into chords (also in the chosen scale), arpeggios and strums, or humanize their timing and velocity. You see the result before you apply it.
- Tempo and time-signature changes inside a song. Add them in a lane above the playlist or in the Tempo and time signature window, drag them to move them. Bar numbers, snapping, the metronome and the count-in follow the signature; stretched samples, recordings, exports and MIDI files follow the tempo.
- Song markers: name the parts of a song above the playlist, click one to play from it, drag to move it. They are saved in the project, and agents can set them.
- Fades on the sounds of the playlist: drag the dots in the corners of a clip. Pull the edge of a sound over the one next to it to crossfade them. Exports and stems have them too.
- An accent color to choose in Settings: violet, blue, teal, green, amber or rose.
- Guides that point at the real controls, from a first beat to automation, versions and effects. The welcome window appears once, the first time; after that, the guides are in Settings and in the Help menu.
- Profiles on this computer. The name of the one in use is written into the versions you save.
- Groups and sends: a mixer track can go into another one, and send part of its sound to others. Playback, exports and stems all follow it.
- Sidechain for the built-in compressor: any mixer track can drive it.
- Sample editor, from a channel's right-click menu: start and end, fades, reverse, loop, a filter, and slicing a sample into a pattern by its hits.
- Time-stretch: samples follow the song's tempo or take any length without changing pitch.
- Recording. Press Record or Shift+R and sing: the take lands on the playlist in time with the song, with a count-in and a live waveform. Choose the microphone and its input, hear yourself directly or through the effects, repeat a few bars and pick the best pass, and record again from the same spot with one click. Recording over an older take keeps it, muted, on a track below. A timing test corrects slow audio hardware. See `docs/RECORDING.md`.
- Vocal effects: Ghostnote Tune (pitch correction, from natural to robotic), Ghostnote Harmony (up to three voices in the song's key), Vocal Strip, De-Esser, Noise Gate and Vocal Doubler. Five ready-made chains put them on a mixer track in one click, in the key of the song.
- Effects show named choices as lists, and the vocal ones show what they are doing: the note being sung and the note it is moved to, or how much they turn down.
- Ghostnote Guitar, a VST3 instrument for electric, hollow-body, steel, nylon, 12-string and bass guitars. Every string is modelled, nothing is sampled; it has its own amp, cabinets, effects, 21 presets, tunings down to Drop A and a playable fretboard. Build it with `npm run build-guitar` (see `docs/GUITAR.md`).
- The command-line tool and the MCP server render VST2 and VST3 plugins instead of leaving them out.
- The MCP server has `ghostnote_plugin`, which lists a plugin's presets and parameters. `ghostnote_compose` sets VSTs up from a `preset` and from values written the plugin's way (`"Amp": "Crunch"`), and takes `buses`, `automation` and `humanize`. It places recordings of any length, such as a vocal, on the arrangement as audio clips, and songs can have up to 128 patterns.
- `npm run official-plugins` installs and updates Ghostnote's own plugins from their releases. Choose for each whether to follow the newest version, stay on one, or keep what is there.

### Fixed

- The title bar no longer overlaps itself in a narrow window: labels go first, then the menus become one button.
- Windows can be moved in the desktop app: take one by its tab or by the dots on its title bar. Arrows on the window under the pointer show the places it can go, and a label says what a drop will do. Floating windows dock the same way. The other windows keep their size, and borders are easier to grab.
- Dock window puts the mixer back at the bottom and the browser at its side, not always on the right.
- Folders inside a sample pack open on the first click. It took two.
- Effects and VSTs that answer late no longer put their track behind the others, in playback and in exports.
- A note right at the border of two sound blocks could play a sample early, or twice when a pattern repeated.
- The playlist is as long as the song, and has as many tracks as it needs. It stopped at 32 bars and 8 tracks: the playhead jumped back to the start while the song played on, and clips further along couldn't be edited. While the song plays, the view now follows the playhead.
- Plugins that print messages while loading (Dexed, for one) no longer end up in the middle of `--json` output or the MCP protocol.
- VST3 plugins with more than 64 parameters keep all their settings when a project is opened or exported. The rest used to be lost.

## [1.0.0]

The first stable release.

### Added

- Plugins > Plugin folders… chooses where plugins are searched. Add the folder your VST2 and VST3 plugins live in (subfolders are searched too) and see how many plugins each folder holds; plugins are found straight away. The command-line tool and the MCP server search the same folders. The Plugins menu also holds Get free plugins, Rescan plugins and Project plugins.
- Every effect has a mix: a knob on its mixer slot and an Amount knob in its window (and in the Equalizer's header) sets how much of the effect is heard, from the untouched signal to all of it. It works the same for built-in effects and VSTs, in playback and in exports, and is saved with the project. The MCP `ghostnote_compose` takes it as `mix`.
- Ghostnote Pluck, a built-in plucked-string instrument for guitar and bass: Brightness, Decay, Pick Position, Tone, Drive and Release. It is in tune across the keyboard and renders in the command-line tool too.
- The MCP server can write music. `ghostnote_compose` turns one description (sounds, patterns of notes and chords, drum hit strings, an arrangement, effects) into a `.gnote` project and can render it to audio in the same call; `ghostnote_instruments` lists the instruments, effects with their parameters, installed VSTs and the sample pack.
- Ghostnote Soft Clip, a built-in effect that rounds off peaks instead of chopping them. Drag the handles on its curve to set the ceiling and the knee.
- Built-in effects open in their own window, like plugins do.
- Piano roll: notes from the pattern's other channels show as muted gray ghosts, and the roll scrolls to a channel's notes when you open it.
- Piano roll: highlight a scale (Major, Minor, the modes, pentatonics, Blues and more) on the grid and the keys.
- Install free plugins one at a time, or all at once, from the Get free plugins window, which also links to each project's source.
- Seven more free plugins to download, mostly for guitar: GRM Guitar, RipplerX and Kars as instruments, AIDA-X, Fire, ScorchCrafter and Wolf Shaper as effects.
- Get free plugins is also in the Add instrument menu, the Add menu and the new Replace with menu.
- Right-click a channel in the rack to replace its sound with an installed plugin; the pattern stays.
- Help > About lists the open-source plugins, with their licenses and links. The README has the same list.
- Channel Rack and Playlist / Piano roll can be closed and brought back from the View menu.

### Changed

- The close button of a window sits at the right end of its header.
- Opening a piano roll or the playlist brings its window back if it was closed.
- Replace with lists only instruments, not effects.
- Numbers beside effect knobs keep a fixed width, so the layout no longer shifts when a value goes from 9 to 10.

### Fixed

- A plugin with no window of its own (Kars, for one) opens a window of its parameters instead of doing nothing.
- A project that uses the built-in sampler was reported as needing a missing plugin, `org.depeche.sampler`.
- In the Export dialog the Cancel button no longer slides out of the dialog next to a long hint.

## [0.0.3]

### Added

- Help > About has a link to sponsor Ghostnote on GitHub.
- A "Get free plugins" button in the Browser downloads the open-source VST plugins Ghostnote knows about, checked against a pinned checksum.

### Changed

- A new project is empty, with seven sounds from the Ghostnote Pack ready in the channel rack.
- The bundled sample pack is now called Ghostnote Pack, and the built-in plugins carry the Ghostnote name.

## [0.0.2]

### Added

- Sounds on the composition show their waveform.
- Sounds have their own look in the pattern list, with a waveform preview, so they're easy to tell apart from patterns.
- Shift+click selects clips with the pen tool.
- Hold Alt while dropping a sound to place it off the grid.
- Crop a sound by dragging either end of it on the composition.
- Rename or delete patterns and sounds: right-click them in the list, or press F2 or Delete.
- Help > About, and Help > What's new.

### Changed

- The arrangement is now called the composition.
- Placing a new clip clears the selection.

### Fixed

- A sound dropped onto the composition stayed silent until you switched to SONG by hand.
- Starting playback from the middle of a sound, or pausing and resuming, was silent.
- Sounds longer than a minute were cut off after 60 seconds.
- The macOS Intel installer failed to build, so releases had no download for Intel Macs.

## [0.0.1]

The first version of Ghostnote.

### Making music

- Channel rack with 16 and 32 step grids, per-channel volume and pan, mute, solo and swing.
- Piano roll with snap, drawing, moving and resizing of notes, and click-to-preview keys.
- Playlist for arranging patterns and audio on tracks: loop, slice, mute, and seek along the ruler.
- Mixer with a master and inserts, 8 effect slots each, and drag-and-drop effect ordering.
- Automation clips for faders, pans, knobs and plugin parameters.
- MIDI input from a hardware controller, and playing from the computer keyboard.
- MIDI file import and export.

### Sounds and plugins

- Built-in instruments: kick, snare, hi-hat, clap, SubSynth and more.
- Built-in effects, including a parametric equalizer with a live spectrum and a limiter.
- VST2 and VST3 instruments and effects.
- DSPF, an open plugin format.
- A browser for sample packs, instruments and plugins.

### Projects

- A project is one `.gnote` file with its samples inside.
- Version control built in: save named versions, see what changed, open an old version, branch.
- Import of folder projects.
- Missing plugins are listed on open, and open-source ones download with one click.

### Output and tools

- Export to WAV or MP3, or as stems (one WAV per mixer track).
- Meters: momentary, short-term and integrated loudness, peaks and spectrum.
- A `ghostnote` command-line tool and MCP server.
- Dockable windows, and a choice of audio output device.
- A live demo that runs in the browser.
