<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/logo-lockup-dark.png">
  <img src="docs/assets/logo-lockup-light.png" alt="Ghostnote" height="72">
</picture>

**Ghostnote :: Your free, open-source studio for beats, melodies and mixes.**

[![version](https://img.shields.io/badge/version-1.2.0-9b78fc?style=flat-square)](#status)
[![platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-2d2d2d?style=flat-square)](#getting-started)
[![plugins](https://img.shields.io/badge/plugins-VST3%20%C2%B7%20VST2%20%C2%B7%20DSPF-9b78fc?style=flat-square)](#plugin-compatibility)
[![built with](https://img.shields.io/badge/built%20with-Rust%20%C2%B7%20Tauri%20%C2%B7%20React-2d2d2d?style=flat-square)](#architecture)
[![license](https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-2d2d2d?style=flat-square)](#license)
[![sponsor](https://img.shields.io/badge/sponsor-%E2%9D%A4-9b78fc?style=flat-square)](https://github.com/sponsors/TimurCravtov)

Try the [live demo](https://ghostnotedaw.com/preview/) in your browser · no install, simulated backend, sound via WebAudio
<br>[Website](https://ghostnotedaw.com/) · [Downloads](https://ghostnotedaw.com/downloads/) · [Docs](https://ghostnotedaw.com/docs/) · [Sponsor](https://github.com/sponsors/TimurCravtov)

</div>

<p align="center">
  <img src="docs/assets/screenshot.png" alt="Ghostnote: channel rack, playlist and mixer" width="900">
</p>

Ghostnote is a digital audio workstation written in Rust with a React interface in a Tauri shell.
Sketch beats in the step sequencer, write melodies in the piano roll, arrange patterns into a song,
and mix everything through a 16-insert mixer with an effect chain. Bring your own sounds with
VST2/VST3 plugins or the open **DSPF** plugin format.

> **Status: `1.2.0`.** The core workflow works end to end: sequence, arrange, mix, export. The installers are not
> code-signed yet, so Windows SmartScreen and macOS Gatekeeper warn the first time you open them.

## Why Ghostnote

Most DAWs are excellent at making sounds and poor at being *projects*. Ghostnote is built around the
gaps they leave:

| Gap in most DAWs | What Ghostnote does about it |
| --- | --- |
| No history: going back means a folder of `song-final-v7` copies | Version control built in: save, see and open versions of a song, all inside one `.gnote` file ([how it works](docs/PROJECT_FORMAT.md)) |
| A project breaks a year later: "missing plugin", a plugin update that sounds different | Plugins are requested by ID and recorded in a lock file; opening a project lists what is missing and downloads open-source plugins with a checked SHA-256 |
| Proprietary, hard-to-read project formats | An open, documented project file (SQLite holding readable JSON), plus the open [DSPF](docs/DSPF_SPEC.md) plugin format |
| "What if the chorus were half-time?" means copying the project | Versions of a song are branches inside the project file |
| Limited scripting, no way for tools or agents to drive the app | A scriptable engine; an MCP server that agents can use on the open project |
| Rendering needs the GUI | The engine already renders offline, so a command-line render is a natural next step |
| Locked to one OS, or paid-only | Windows, macOS and Linux, free and open source |

It is deliberately *not* trying to out-feature the big DAWs at multitrack recording, comping or
warping. The aim is a fast, pattern-first workflow whose projects you can trust, share and version.

## Features

**Workflow**

- **Window layout like FL Studio.** Every tool is its own window. Drag a title tab to re-dock it,
  split the screen, stack windows as tabs, pull a window out as a floating one, pin it back,
  maximize it, or resize it by its edges. Your layout is remembered between sessions, and
  **View → Reset window layout** brings the default back.
- **Channel Rack.** 16 and 32 step grids, per-channel volume and pan, mute and solo, swing,
  up to 128 patterns, and drag-and-drop for samples and plugins.
- **Piano Roll.** Click-to-preview keyboard, snap (`1/4`, `1/8`, `1/16`, `1/32`), draw, move and
  resize notes, a velocity lane, and live playhead. Play notes from your computer keyboard.
- **Playlist.** Arrange patterns on tracks, loop, slice, mute and seek along a ruler. Tempo and time
  signature can change anywhere in the song.
- **Mixer.** Master plus 16 inserts, 8 effect slots per insert with drag-and-drop ordering and
  bypass, live level meters.
- **Recording.** One click records a microphone or an instrument onto the playlist: count-in, live
  waveform, hearing yourself with or without effects, repeated takes to choose from, and takes that
  land on the beat. See [`docs/RECORDING.md`](docs/RECORDING.md).
- **Automation clips.** Right-click any fader, pan or knob (mixer, effects, plugins) and choose
  **Create automation clip**. Draw points on the playlist; each point can be linear, a step or a
  smooth curve.
- **Meters.** A Meters window shows momentary, short-term and integrated loudness (LUFS), peaks, a
  spectrum and a loudness history on the master bus.
- **Export.** Render to WAV or MP3, or export **stems**: one WAV per mixer track, all the same
  length. It renders in the background while you keep working. Export the song or a pattern as a
  **MIDI** file, and import `.mid` files as new patterns.
- **Freeze.** Right-click a channel and choose **Freeze**: a recording of the instrument plays in the
  song and its plugin is closed, which saves processor time. Its fader, pan, mixer track, effects and
  the tempo can still be changed. The recording ends where the song ends, and in pattern mode a frozen
  instrument is silent. After changing its notes choose **Freeze again**, or **Unfreeze** to have the
  instrument back.
- **MIDI input.** Pick a hardware controller in the status bar and play the selected instrument, with
  its pitch and mod wheels. Right-click any knob or fader and choose **Learn MIDI control** to move it
  from the controller.
- **Command line and MCP.** `ghostnote` renders, exports and checks projects without the app, and
  `ghostnote mcp` lets an AI agent do the same, including writing a whole song from a description
  and rendering it. See [`docs/CLI.md`](docs/CLI.md).
- **Agents.** Claude Code and others can work in the project you have open, with every change in the
  undo history. See [`docs/AGENTS_IN_APP.md`](docs/AGENTS_IN_APP.md).

**Sound**

- **Built-in instruments.** Analog-style Kick, Snare, Hi-Hat, Clap, Tom, Cymbal and
  Percussion (rimshot, cowbell, wood block, shaker, tambourine, conga, triangle), an 8-voice **SubSynth**
  (saw, square, triangle, sine, resonant filter, ADSR), **Ghostnote Pluck** (a plucked-string guitar
  and bass with brightness, pick position and drive) and a sampler.
- **Built-in effects.** A 7-band parametric equalizer with a live spectrum, a 3-band EQ, compressor,
  reverb, delay, chorus, saturator, soft clipper, limiter and a master tone and width control.
- **Vocal effects.** Pitch correction (**Ghostnote Tune**), harmonies in the song's key, a vocal strip, a
  de-esser, a noise gate and a doubler, also as ready-made chains.
- **VST2 / VST3 hosting.** Load third-party instruments and effects. Plugins are scanned from
  `plugins/vst3`, `plugins/vst2`, folders you add yourself and your system folders, and open-source ones such as Dexed and
  Surge XT can be fetched with one command. See [Plugin compatibility](#plugin-compatibility).
- **DSPF.** An open, C-ABI plugin format for instruments and effects, written in Rust or any
  language with C FFI. See [`docs/DSPF_SPEC.md`](docs/DSPF_SPEC.md).
- **Sample packs.** Browse the packs in [`packs/`](packs) straight from the browser window.

**Projects**

- Save a song as one `.gnote` file, with version history built in.

## Plugin compatibility

Ghostnote hosts third-party **VST3** and **VST2** plugins next to its built-in instruments and
effects and the open **DSPF** format.

| Format | As an instrument | As a mixer effect | The plugin's own window |
| --- | :---: | :---: | :---: |
| VST3 | yes | yes | Windows |
| VST2 | yes | yes | Windows |
| DSPF | yes | yes | parameter panel |

- **Instruments** take MIDI notes from the step sequencer, the piano roll and your computer keyboard,
  and appear in the Channel Rack like any built-in instrument.
- **Effects** go into any of the 8 slots on each of the 16 mixer inserts, with drag-and-drop
  ordering and bypass.
- **Parameters.** Up to 256 parameters per plugin are exposed for automation-style control from the UI.
- **Discovery.** Plugins are found in `plugins/vst3`, `plugins/vst2`, the folders you add under
  **Plugins > Plugin folders…**, and the system plugin folders, both shared and your own.
  Use the rescan button in the browser panel after installing one.
- **Ready-made plugins.** The **Get free plugins** button in the Browser (or `npm run fetch-plugins`)
  downloads open-source ones, one at a time or all at once. The full list, with licenses and links to
  each project, is under [Open-source plugins](#open-source-plugins) below. Those downloads are
  Windows x64 builds, and the binaries are never committed.
- **Missing plugins.** Opening a project that uses plugins you do not have shows a list: open-source
  ones download with one click (checked against a pinned SHA-256 before anything is unpacked), the
  rest say what to install yourself. Channels stay in place until the plugin is found.
- **Platforms.** The plugin's own editor window is only implemented on Windows so far. The VST
  hosting code also covers macOS and Linux, but there you work through the plugin's parameters.
- **Not supported yet:** AU, CLAP and AAX. The [browser demo](https://ghostnotedaw.com/preview/)
  has no plugin hosting.

### Open-source plugins

These are separate programs made by other people, under their own licenses. Ghostnote does not
include or change them: it downloads each one from the project's own release page, checks it
against a pinned SHA-256, and loads it like any other VST. The list lives in
[`plugins/default-plugins.json`](plugins/default-plugins.json).

| Plugin | What it is | Format | License |
| --- | --- | --- | --- |
| [Dexed](https://github.com/asb2m10/dexed) | FM synth (DX7-style) | VST3 | GPL-3.0 |
| [Surge XT](https://github.com/surge-synthesizer/surge) | Hybrid / wavetable synth | VST3 | GPL-3.0 |
| [Monique](https://github.com/surge-synthesizer/monique-monosynth) | Analog-style mono synth | VST3 | GPL-3.0 OR MIT |
| [JC303](https://github.com/midilab/jc303) | TB-303 style acid bass | VST3 | GPL-3.0 |
| [String Machine](https://github.com/jpcima/string-machine) | String ensemble synth | VST2 | BSL-1.0 |
| [Surge XT Effects](https://github.com/surge-synthesizer/surge) | Multi-FX rack (EQ, reverb, delay, distortion, compressor) | VST3 | GPL-3.0 |
| [Airwindows Consolidated](https://github.com/baconpaul/airwin2rack) | Mixing & mastering suite (300+ FX: Mastering, ClipOnly2, Pressure, ToTape, EQ) | VST3 | MIT |
| [Dragonfly Hall Reverb](https://github.com/michaelwillis/dragonfly-reverb) | Concert hall reverb effect | VST3 | GPL-3.0 |
| [Dragonfly Plate Reverb](https://github.com/michaelwillis/dragonfly-reverb) | Studio plate reverb effect | VST3 | GPL-3.0 |
| [Dragonfly Room Reverb](https://github.com/michaelwillis/dragonfly-reverb) | Drum & acoustic room reverb effect | VST3 | GPL-3.0 |
| [AIDA-X](https://github.com/AidaDSP/AIDA-X) | Guitar amp & pedal modeler (neural models) | VST3 | GPL-3.0 |
| [Fire](https://github.com/jerryuhoo/Fire) | Guitar distortion & saturation (multiband) | VST3 | AGPL-3.0 |
| [Wolf Shaper](https://github.com/wolf-plugins/wolf-shaper) | Waveshaper distortion (drive for guitar and bass) | VST3 | GPL-3.0 |
| [Kars](https://github.com/DISTRHO/DPF-Plugins) | Plucked-string synth (Karplus-Strong, guitar-like) | VST3 | ISC |
| [GRM Guitar](https://github.com/innermost47/grm-guitar-vst) | Physically modelled guitar (every string, pick and body is simulated) | VST3 | AGPL-3.0 |
| [RipplerX](https://github.com/tiagolr/ripplerx) | Physical-modelling synth (plucked strings, bars, bells) | VST3 | GPL-3.0 |
| [ScorchCrafter](https://github.com/osxmidi/ScorchCrafter-JUCE) | Guitar amp head (Marshall-style distortion) | VST3 | GPL-3.0 |

Guitar: AIDA-X, Fire, Wolf Shaper and ScorchCrafter are effects, so load them in a mixer slot. GRM Guitar, RipplerX and Kars are instruments.

## Version control, built in

A project is one `.gnote` file holding the song, its samples and its whole version history. There is
no Git to install and no folder to manage.

- **Save a version** (**File > Save version…**): give it a name, and optionally pick a directory to
  also get that version as a `.gnote` file of its own.
- **See your versions** in the **History** panel (`Ctrl`+`Shift`+`G`, or the branch in the status
  bar), with the files each one changed.
- **Open any version** to look at the song as it was, then go back to the latest, restore it, or
  start a branch from it.
- **Branch** to try an idea ("what if the chorus was half-time?"), and stage and commit only some
  changes when you want that level of control.

<p align="center">
  <img src="docs/assets/screenshot-history.png" alt="Ghostnote with the History panel open on an older version of a song" width="900">
</p>

**File > Save** (`Ctrl`+`S`) saves without making a version. Folder projects from older releases
come in with **File > Import project folder**. Details, including the file layout, are in
[`docs/PROJECT_FORMAT.md`](docs/PROJECT_FORMAT.md).

## Getting started

> **Just want to look around?** Open the [live demo](https://ghostnotedaw.com/preview/). It is the same
> interface running in the browser with a mock backend (no VST hosting, no files). It is built from `ui/` by
> `.github/workflows/pages.yml` on every push to `main`.

You need [Rust](https://rustup.rs) (stable), [Node.js](https://nodejs.org) 18 or newer and
[Git](https://git-scm.com/downloads) to clone the repository.
On Linux, install the Tauri system dependencies first (see the
[Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)).

```bash
git clone https://github.com/TimurCravtov/Ghostnote.git
cd Ghostnote/ui
npm install
npm run tauri:dev
```

This starts the Vite dev server, then builds and opens the desktop app. UI edits hot-reload,
and Rust edits rebuild and restart the app.

### Just the interface, in a browser

```bash
cd ui
npm run dev
```

Open <http://localhost:5173>. Outside Tauri the UI runs against a mock backend with a demo
project and WebAudio previews, so nothing touches your disk. It is the quickest way to work on
the interface.

### Build an installer

```bash
cd ui
npm run tauri:build
```

### Get some synths (optional)

```bash
cd ui
npm run fetch-plugins
```

Downloads the open-source plugins listed in
[`plugins/default-plugins.json`](plugins/default-plugins.json), verified against pinned SHA-256
hashes, into `plugins/vst3` and `plugins/vst2`. They are gitignored and never committed.

Ghostnote's own plugins, which you can [play in your browser](https://plugins.ghostnotedaw.com/), come from [GhostnotePlugins](https://github.com/TimurCravtov/GhostnotePlugins/releases):

```bash
npm run official-plugins                       # install or update them
npm run official-plugins -- choose             # pick for each: newest, a version, keep, remove
npm run official-plugins -- use guitar 1.0.0   # stay on one version
```

What you choose is kept in [`plugins/official-plugins.json`](plugins/official-plugins.json). A plugin you built
yourself is only replaced when you name it, as in `update guitar`. Restart the app afterwards.

## Keyboard shortcuts

On a Mac, `Ctrl` is `Cmd`. All but the note keys and `Esc` can be changed in Help > Keyboard shortcuts.

| Key | Action |
| --- | --- |
| `Space` | Play / pause, stop recording |
| `Shift` + `R` | Record, and stop recording |
| `L` | Switch between pattern and song mode |
| `Ctrl` + `K`, `Ctrl` + `Shift` + `P` or `F1` | Search commands, windows and settings |
| `Ctrl` + `,` | Settings |
| `Ctrl` + `Z` / `Ctrl` + `Shift` + `Z` | Undo / redo |
| `Ctrl` + `O` / `Ctrl` + `S` / `Ctrl` + `Shift` + `S` | Open / save / save as |
| `Ctrl` + `=` / `Ctrl` + `-` / `Ctrl` + `0` | Zoom in / out / reset |
| `F5` / `F6` / `F7` | Playlist / Channel rack full screen / switch between playlist and piano roll |
| `F9` or `Ctrl` + `J` | Show or hide the mixer |
| `Ctrl` + `B` or `Alt` + `F8` | Show or hide the browser |
| `Ctrl` + `Shift` + `G` | Show or hide Versions |
| `Z`–`M`, `Q`–`I` | Play notes from the computer keyboard |
| `[` / `]` | Change keyboard octave |
| `Esc` | Leave a maximized window |

## Architecture

Ghostnote is a Cargo workspace plus a web UI.

| Path | Purpose |
| --- | --- |
| `ui/` | React + Vite interface, including the dockable window manager |
| `crates/tauri-app` | Tauri 2 desktop shell: the main app |
| `crates/engine` | Real-time `cpal` audio engine, lock-free command queue, sequencer, project model |
| `crates/dspf-api` | Stable C-ABI plugin spec, safe Rust SDK and `export_dspf_plugin!` macro |
| `crates/dspf-host` | Dynamic library loader and unified plugin registry |
| `crates/plugins-builtin` | Built-in drums, synths, sampler and effects |
| `crates/vst-host` | VST2 and VST3 plugin hosting |
| `crates/project` | `.gnote` project files with built-in version history, the plugin registry and downloads |
| `crates/cli` | The `ghostnote` command-line tool and MCP server |
| `crates/guitar-vst` | Ghostnote Guitar, a VST3 guitar and bass ([docs](docs/GUITAR.md)) |
| `crates/orchestra-vst` | Ghostnote Orchestra, a VST3 symphony orchestra ([docs](docs/ORCHESTRA.md)) |
| `crates/example-plugin` | `FM Bell`, an external DSPF plugin proving dynamic loading end to end |
| `crates/app` | Early `egui` frontend (the workspace default member, not the main app) |

Useful checks:

```bash
cd ui && npx tsc -b          # type-check the interface
cargo check -p depeche-tauri # check the Tauri crate and its capabilities
cargo test -p engine -p ghostnote-project -p ghostnote-cli   # engine, project files and the CLI
```

### Writing a plugin

```bash
cargo build --release -p dspf-fm-bell        # build the example plugin
mkdir -p plugins && cp target/release/libdspf_fm_bell.so plugins/   # .dll on Windows, .dylib on macOS
```

Then rescan plugins in the browser window and add **FM Bell** to the rack.

## Support

Ghostnote is free, with no ads and no account. If it is useful to you, you can support its development by
[sponsoring it on GitHub](https://github.com/sponsors/TimurCravtov). Starring the repository and telling a
friend help too.

## Contributing

Issues and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) for setup, checks and
commit conventions, and please follow our [Code of Conduct](CODE_OF_CONDUCT.md).

## License

Dual-licensed under [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
