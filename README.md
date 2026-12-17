<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/logo-lockup-dark.png">
  <img src="docs/assets/logo-lockup-light.png" alt="Ghostnote" height="72">
</picture>

**Ghostnote :: Your free, open-source studio for beats, melodies and mixes.**

[![version](https://img.shields.io/badge/version-0.0.1-9b78fc?style=flat-square)](#status)
[![platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-2d2d2d?style=flat-square)](#getting-started)
[![plugins](https://img.shields.io/badge/plugins-VST3%20%C2%B7%20VST2%20%C2%B7%20DSPF-9b78fc?style=flat-square)](#plugin-compatibility)
[![built with](https://img.shields.io/badge/built%20with-Rust%20%C2%B7%20Tauri%20%C2%B7%20React-2d2d2d?style=flat-square)](#architecture)
[![license](https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-2d2d2d?style=flat-square)](#license)

Try the [live demo](https://timurcravtov.github.io/Ghostnote/preview/) in your browser · no install, simulated backend, sound via WebAudio
<br>[Website](https://timurcravtov.github.io/Ghostnote/) · [Downloads](https://timurcravtov.github.io/Ghostnote/downloads/) · [Docs](https://timurcravtov.github.io/Ghostnote/docs/)

</div>

<p align="center">
  <img src="docs/assets/screenshot.png" alt="Ghostnote: channel rack, playlist and mixer" width="900">
</p>

Ghostnote is a digital audio workstation written in Rust with a React interface in a Tauri shell.
Sketch beats in the step sequencer, write melodies in the piano roll, arrange patterns into a song,
and mix everything through a 14-insert mixer with an effect chain. Bring your own sounds with
VST2/VST3 plugins or the open **DSPF** plugin format.

> **Status: `0.0.1`, early preview.** The core workflow works, but expect rough edges and breaking
> changes to project files and APIs.

## Why Ghostnote

Most DAWs are excellent at making sounds and poor at being *projects*. Ghostnote is built around the
gaps they leave:

| Gap in most DAWs | What Ghostnote does about it |
| --- | --- |
| Projects are opaque binary blobs, so no diff, no merge | Git-native project folders with small, diffable files ([design](docs/GIT_NATIVE.md)) |
| A project breaks a year later: "missing plugin", a plugin update that sounds different | Plugins are requested by ID and recorded in a lock file; opening a project lists what is missing and downloads open-source plugins with a checked SHA-256 |
| Proprietary, hard-to-read project formats | Open, documented, human-readable files, plus the open [DSPF](docs/DSPF_SPEC.md) plugin format |
| "What if the chorus were half-time?" means copying the project | Versions of a song are Git branches |
| Limited scripting, no way for tools or agents to drive the app | A scriptable engine; an MCP server is planned |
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
  four switchable patterns, and drag-and-drop for samples and plugins.
- **Piano Roll.** Click-to-preview keyboard, snap (`1/4`, `1/8`, `1/16`, `1/32`), draw, move and
  resize notes, a velocity lane, and live playhead. Play notes from your computer keyboard.
- **Playlist.** Arrange patterns on tracks, loop, slice, mute and seek along a ruler.
- **Mixer.** Master plus 14 inserts, 8 effect slots per insert with drag-and-drop ordering and
  bypass, live level meters.
- **Automation clips.** Right-click any fader, pan or knob (mixer, effects, plugins) and choose
  **Create automation clip**. Draw points on the playlist; each point can be linear, a step or a
  smooth curve.
- **Meters.** A Meters window shows momentary, short-term and integrated loudness (LUFS), peaks, a
  spectrum and a loudness history on the master bus.
- **Export.** Render to WAV or MP3, or export **stems**: one WAV per mixer track, all the same
  length. Export the song or a pattern as a **MIDI** file, and import `.mid` files as new patterns.
- **MIDI input.** Pick a hardware controller in the status bar and play the selected instrument.
- **Command line and MCP.** `ghostnote` renders, exports and checks projects without the app, and
  `ghostnote mcp` lets an AI agent do the same. See [`docs/CLI.md`](docs/CLI.md).

**Sound**

- **Built-in instruments.** Analog-style Kick, Snare, Hi-Hat and Clap, an 8-voice **SubSynth**
  (saw, square, triangle, sine, resonant filter, ADSR) and a sampler.
- **Built-in effects.** A 7-band parametric equalizer with a live spectrum, a limiter and a
  master tone control.
- **VST2 / VST3 hosting.** Load third-party instruments and effects. Plugins are scanned from
  `plugins/vst3`, `plugins/vst2` and your system folders, and open-source ones such as Dexed and
  Surge XT can be fetched with one command. See [Plugin compatibility](#plugin-compatibility).
- **DSPF.** An open, C-ABI plugin format for instruments and effects, written in Rust or any
  language with C FFI. See [`docs/DSPF_SPEC.md`](docs/DSPF_SPEC.md).
- **Sample packs.** Browse the packs in [`packs/`](packs) straight from the browser window.

**Projects**

- Save and load human-readable `.dsp` (JSON) projects.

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
- **Effects** go into any of the 8 slots on each of the 14 mixer inserts, with drag-and-drop
  ordering and bypass.
- **Parameters.** Up to 256 parameters per plugin are exposed for automation-style control from the UI.
- **Discovery.** Plugins are found in `plugins/vst3`, `plugins/vst2` and the system plugin folders.
  Use the rescan button in the browser panel after installing one.
- **Ready-made plugins.** `npm run fetch-plugins` downloads open-source ones: Dexed, Surge XT,
  Surge XT Effects, Monique, JC303, String Machine, Airwindows Consolidated and the Dragonfly
  reverbs. Those downloads are Windows x64 builds, and the binaries are never committed.
- **Missing plugins.** Opening a project that uses plugins you do not have shows a list: open-source
  ones download with one click (checked against a pinned SHA-256 before anything is unpacked), the
  rest say what to install yourself. Channels stay in place until the plugin is found.
- **Platforms.** The plugin's own editor window is only implemented on Windows so far. The VST
  hosting code also covers macOS and Linux, but there you work through the plugin's parameters.
- **Not supported yet:** AU, CLAP and AAX. The [browser demo](https://timurcravtov.github.io/Ghostnote/preview/)
  has no plugin hosting.

## Git-native projects

A Ghostnote project is a **folder** you can version, branch and share, not a single binary blob.
**Git 2.23 or newer is required** for the desktop app: Ghostnote checks for it on startup and, if
it is missing, shows a dialog with the download page and an install command for your system.

```text
my-song/
├─ my-song.gnote      # double-click to open the project in Ghostnote (holds no music)
├─ ghostnote.toml     # manifest: name, tempo, rack order, plugin requirements
├─ ghostnote.lock     # plugins the project uses
├─ channels/  patterns/  arrangement.json  mixer.json   # small files, stable field order
├─ samples/           # your audio, copied in and hashed (Git LFS ready)
├─ .gitignore         # generated: caches, exports and plugin binaries stay out of Git
├─ .gitattributes     # generated: LF line endings and LFS rules for audio
└─ .ghostnote/        # local cache, never committed
```

- **Double-click to open.** Every project holds a small `<folder name>.gnote` file, and the
  installed app registers the `.gnote` type, so opening that file opens the project. Projects saved
  before this get one the next time you open them in the app. **File → Open project…** picks a
  `.gnote` file too, and `ghostnote info my-song/my-song.gnote` works on the command line.
- **Save as project folder** (**File** menu, `Ctrl`+`S`): writes only the files that changed, so a
  small edit is a small Git diff. **Open project folder** loads one back; **Open .dsp file** still
  works for old projects.
- **Git in the app.** The **Source Control** window (`Ctrl`+`Shift`+`G`, or the branch in the
  status bar) runs the real `git` in your project folder: initialize a repository, stage and
  discard changes, commit, browse history, switch or create branches (song versions) and restore an
  earlier version.
- **Plugins by ID, not by path.** Projects record plugin IDs such as `ext.vst3.Dexed`, never file
  paths. Opening a project on a new machine lists the plugins it lacks and downloads the
  open-source ones with a checked SHA-256 (File → Project plugins…).
- **Built-in `.gitignore` and `.gitattributes`.** Created with every project and never overwritten.

Implemented today: the folder format, the Git integration, the Git requirement and the plugin
resolver. Still planned: a side-by-side "what changed" view for song variations, and a merge driver
that understands patterns. The design and rollout stages are in
[`docs/GIT_NATIVE.md`](docs/GIT_NATIVE.md). The [browser demo](https://timurcravtov.github.io/Ghostnote/preview/)
has no filesystem, so its Source Control window runs on simulated data.

<p align="center">
  <img src="docs/assets/screenshot-git.png" alt="The Source Control window next to the channel rack" width="900">
</p>

## Getting started

> **Just want to look around?** Open the [live demo](https://timurcravtov.github.io/Ghostnote/preview/). It is the same
> interface running in the browser with a mock backend (no VST hosting, no files). It is built from `ui/` by
> `.github/workflows/pages.yml` on every push to `main`.

You need [Rust](https://rustup.rs) (stable), [Node.js](https://nodejs.org) 18 or newer and
[Git](https://git-scm.com/downloads) 2.23 or newer (the app uses it for project history).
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

## Keyboard shortcuts

| Key | Action |
| --- | --- |
| `Space` | Play / pause |
| `L` | Switch between pattern and song mode |
| `F5` / `F6` / `F7` | Studio / Channel rack / Piano roll |
| `F9` | Show or hide the mixer |
| `Alt` + `F8` | Show or hide the browser |
| `Ctrl` + `Shift` + `G` | Show or hide Source Control |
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
| `crates/project` | Git-native project folders, the plugin registry and downloads, and the system `git` wrapper |
| `crates/cli` | The `ghostnote` command-line tool and MCP server |
| `crates/example-plugin` | `FM Bell`, an external DSPF plugin proving dynamic loading end to end |
| `crates/app` | Early `egui` frontend (the workspace default member, not the main app) |

Useful checks:

```bash
cd ui && npx tsc -b          # type-check the interface
cargo check -p depeche-tauri # check the Tauri crate and its capabilities
cargo test -p engine -p ghostnote-project -p ghostnote-cli   # engine, project folders and the CLI
```

### Writing a plugin

```bash
cargo build --release -p dspf-fm-bell        # build the example plugin
mkdir -p plugins && cp target/release/libdspf_fm_bell.so plugins/   # .dll on Windows, .dylib on macOS
```

Then rescan plugins in the browser window and add **FM Bell** to the rack.

## Contributing

Issues and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) for setup, checks and
commit conventions, and please follow our [Code of Conduct](CODE_OF_CONDUCT.md).

## License

Dual-licensed under [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
