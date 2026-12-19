# Changelog

## [Unreleased]

### Added

- Ghostnote Soft Clip, a built-in effect that rounds off peaks instead of chopping them. Drag the handles on its curve to set the ceiling and the knee.
- Built-in effects open in their own window, like plugins do.
- Piano roll: notes from the pattern's other channels show as muted gray ghosts, and the roll scrolls to a channel's notes when you open it.
- Piano roll: highlight a scale (Major, Minor, the modes, pentatonics, Blues and more) on the grid and the keys.
- Install free plugins one at a time, or all at once, from the Get free plugins window, which also links to each project's source.
- Four more free plugins to download: AIDA-X and Fire for guitar, Wolf Shaper, and the Kars plucked-string synth.
- Get free plugins is also in the Add instrument menu, the Add menu and the new Replace with menu.
- Right-click a channel in the rack to replace its sound with an installed plugin; the pattern stays.
- Help > About lists the open-source plugins, with their licenses and links. The README has the same list.
- Channel Rack and Playlist / Piano roll can be closed and brought back from the View menu.

### Changed

- The close button of a window sits at the right end of its header.
- Opening a piano roll or the playlist brings its window back if it was closed.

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
