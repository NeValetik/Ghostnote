# Git-native projects

> **Status.** Stages 1 (format) and 3 (Git basics in the UI) are implemented, along with the Git
> requirement below. Stages 2 (resolver and registry), 4 (variations) and 5 (smart merge) are still
> design. Details of those will change as they are built.

## Why

A song is source code that happens to make noise. It should be possible to:

- keep a project in Git and read a **meaningful diff** ("snare moved from step 5 to 6", not a 4 MB
  blob changed);
- **branch and merge** ideas ("what if the chorus was half-time?") without copying folders;
- **open a project on another machine** and have its plugins and samples resolved for you;
- know exactly **which plugin versions** a project was made with, so it sounds the same next year.

## A project is a folder

```text
my-song/
├─ ghostnote.toml        # manifest: name, format version, tempo, plugin requirements
├─ ghostnote.lock        # resolved plugins: exact version, source, SHA-256
├─ channels/             # one small file per channel (instrument, mixer routing, plugin state)
│  ├─ 001-kick.json      # numbered by channel ID
│  └─ 002-bass.json
├─ patterns/             # one file per pattern: steps and notes
│  ├─ 01-verse.json      # the prefix is the pattern order
│  └─ 02-chorus.json
├─ arrangement.json      # playlist: which pattern plays where
├─ mixer.json            # inserts, effect chains, sends
├─ samples/              # your own audio (see "Samples")
├─ .gitignore            # created by Ghostnote, see below
├─ .gitattributes        # created by Ghostnote, see below
└─ .ghostnote/           # local cache, never committed
   ├─ plugins/           # downloaded plugin binaries
   ├─ peaks/             # waveform caches
   └─ autosave/
```

Rules that keep it diff- and merge-friendly:

- **Stable IDs, not positions.** Channels, patterns, notes and clips get an ID (short, random, stored
  in the file). Reordering a list never rewrites every item.
- **Deterministic output.** Fields are always written in the same order, lists are sorted, numbers
  are formatted one way, files end with a newline. Saving without changes produces no diff. Steps
  that are off are not stored at all, only the hits.
- **Small files.** A change to one pattern touches one file.
- **No volatile data.** No timestamps, window layout, zoom levels, or cursor positions in
  committed files. Those live in `.ghostnote/`.

## The manifest

`ghostnote.toml` says what the project *needs*. It is written by Ghostnote and safe to edit by hand.

```toml
[project]
name = "My Song"
format = 1                 # project format version, for migrations
tempo = 122.0

# Plugins are requested by ID and a version requirement, never by file path.
[plugins."org.depeche.sub-synth"]            # built-in, ships with the app

[plugins."vst3:<class-id>"]                  # VST3, e.g. Dexed
name = "Dexed"
version = "^1.0"

[plugins."org.depeche.example.fm-bell"]      # DSPF
version = "0.1"
source = "https://github.com/example/fm-bell"
```

### Plugin IDs

| Kind | ID is built from |
| --- | --- |
| Built-in | reverse-DNS id, e.g. `org.depeche.sub-synth` (these IDs predate the Ghostnote name and will be migrated) |
| DSPF | the `id` in the plugin descriptor (see [DSPF spec](DSPF_SPEC.md)) |
| VST3 | the class ID (CID) of the processor, plus a readable alias |
| VST2 | the 4-character unique ID plus vendor, plus a readable alias |

IDs are what get saved in channels and mixer slots, so a project never contains a path on your disk.

## The lock file

`ghostnote.lock` records what was *actually* resolved, like `Cargo.lock` or `package-lock.json`:

```toml
[[plugin]]
id = "vst3:<class-id>"
name = "Dexed"
version = "1.0.2"
source = "registry"
url = "https://…/dexed-1.0.2-linux-x86_64.zip"
sha256 = "9f2c…"
platforms = ["linux-x86_64", "macos-universal", "windows-x86_64"]
```

Commit both files. On a new machine, `ghostnote install` (and opening the project in the app) reads
the lock file, downloads each plugin for the current platform into `.ghostnote/plugins/`, **checks
the SHA-256**, and reports anything it could not resolve. Downloads never run code; a mismatching
hash is an error, not a warning.

The existing `npm run fetch-plugins` and
[`plugins/default-plugins.json`](../plugins/default-plugins.json) already do this for the default
synths, so the resolver builds on that.

### Where plugins come from

1. **Built-in.** Nothing to download.
2. **The Ghostnote registry.** A public Git repository of index files (id, versions, per-platform
   URLs, hashes, license). Anyone can send a pull request to add a plugin.
3. **A direct source.** A URL or Git repository named in the manifest.
4. **Manual.** Proprietary plugins that cannot be redistributed. The project still records the ID
   and name; Ghostnote shows "install this plugin yourself" with a link and keeps the channel,
   routing and saved state intact so the project loads as soon as the plugin is present.

Only open-source or redistributable plugins go in the registry.

## Plugin state

A plugin's saved parameters are stored per channel next to its plugin ID, as readable JSON where the
plugin exposes named parameters, and as a base64 blob only when it does not. Blobs are kept in
their own file so a large binary state never hides a small change.

## Samples

- Small samples live in `samples/` and are committed.
- Large audio is better in [Git LFS](https://git-lfs.com). The generated `.gitattributes` marks
  `*.wav`, `*.flac`, `*.aiff` and `*.mp3` as LFS, and the app tells you if LFS is not installed.
- Samples are referenced by project-relative path and content hash, so a moved or replaced file is
  noticed.

## Built-in `.gitignore`

Creating a project writes this file (and never overwrites yours):

```gitignore
# Ghostnote
.ghostnote/
exports/
*.autosave
*.tmp

# Plugin binaries are resolved from ghostnote.lock, never committed
/plugins/

# OS and editor noise
.DS_Store
Thumbs.db
*.swp
```

## Git inside the app

Built in stages; each stage is useful on its own.

1. **Format.** *Implemented.* Folder layout, manifest, lock file, generated `.gitignore` and
   `.gitattributes`, import and export of `.dsp` files (`crates/project`). Saving writes only the
   files that changed and removes the ones that no longer exist.
2. **Resolver.** *Planned.* `ghostnote install`, the registry, hash checking, a "missing plugins"
   panel. Until then, `ghostnote.lock` lists the plugins in use and `ext.*` plugins are marked
   `source = "manual"`.
3. **Git basics in the UI.** *Implemented.* `git init` for a project folder, a status indicator,
   staging, **checkpoints** (commit with a message), history, restoring a version, and creating and
   switching branches. Uses the system `git`.
4. **Variations.** *Planned.* Branches presented as song versions, with a side-by-side "what
   changed" view for patterns, arrangement and mixer.
5. **Smart merge.** *Planned.* A merge driver that understands patterns and the arrangement, so two
   people (or two branches) editing different channels merge without conflict.

### Git is required

The desktop app needs the system `git`, **version 2.23 or newer** (for `git switch` and
`git restore`). It runs `git --version` at startup and whenever the window regains focus. If Git is
missing or too old, a dialog blocks the app and offers:

- a **Download Git** button (opens the official page at git-scm.com, nothing is downloaded or
  installed silently), and
- the package-manager command for your system (`winget`, Homebrew, `apt`, `dnf`, `pacman` or `zypper`), which you
  can copy.

The dialog closes as soon as Git is found; there is nothing to restart in most cases. Ghostnote
never reads your Git credentials: every command runs with prompts disabled, and a commit falls back
to a `Ghostnote user` identity only if you have not configured one.

The library tests in `crates/project` run the real `git` (`cargo test -p ghostnote-project`), including a
test that checks the app's behaviour when Git is missing and when it is too old.

## Open questions

- Registry hosting and trust model (signing, review).
- How to represent automation once it exists, so it stays diffable.
- Whether the audio engine's offline renders should be reproducible bit for bit, so a commit can
  carry a verified `exports/` hash.
- Git LFS by default, or opt in.
