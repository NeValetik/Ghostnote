# Project files and version history

A Ghostnote project is **one file**: `My Song.gnote`. It holds the song, the samples it uses and its
whole version history. Copy it, send it or back it up like any other document. There is no folder
next to it, and nothing to install: version control is built into Ghostnote and does not use Git.

## Using it

- **File > New project** creates a `.gnote` file. **Open project** (or a double-click) opens one.
- **Ctrl+S** saves into the file. **Save as** makes a copy, history included.
- **File > Save version** records everything as a named version (a commit), and can also write that
  version into a directory you choose as a `.gnote` file of its own. Such a copy holds that version
  and the ones before it: nothing newer, and no other branches.
- **History** (`Ctrl`+`Shift`+`G`, or the branch in the status bar) lists what changed since the last
  version and every version on the branch. Stage and commit changes selectively, or create a branch
  to try an idea ("what if the chorus was half-time?").
- **Open** on a version shows the song as it was, like checking out a commit in Git. The branch does
  not move. Go back with **Back to latest**, or create a branch there to keep working from it.
- Switching branches and restoring a checkpoint are refused while there are uncommitted changes, so
  neither can throw work away. Commit or discard first.
- **Restore** on a version brings it back as staged changes, which you commit as a new version.
  History is never rewritten.

There is no merging of branches yet, and no syncing between computers beyond moving the file.

## Inside the file

A `.gnote` file is an SQLite database (`application_id` = `GNOT`, `user_version` = 1):

| Table | Holds |
| --- | --- |
| `objects` | file contents, keyed by SHA-256. A sample used by fifty checkpoints is stored once |
| `files` | two trees of `path -> hash`: `saved` (what opens) and `staged` (what the next commit takes) |
| `commits` | id, parent, tree, message, author, time |
| `branches` | name and the checkpoint it points at |
| `meta` | the current branch, and the older version that is open, if one is |

A tree describes the project as small files:

```text
ghostnote.toml         # manifest: name, format version, tempo, plugin requirements
ghostnote.lock         # resolved plugins: exact version, source, SHA-256
channels/001-kick.json # one per channel: instrument, mix, plugin parameters
patterns/01-verse.json # one per pattern: steps and notes
state/channel-003.json  # what a VST keeps to itself, as base64; effect-02-1.json is mixer track 2, slot 1
arrangement.json       # playlist, automation, song markers, tempo and time-signature changes
mixer.json             # inserts and effect chains
samples/kick.wav       # audio used by sampler channels
```

The files are written deterministically (fixed field order, sorted lists, no timestamps), so a
change to one pattern is a change to one entry, and saving an unchanged project changes nothing.

While a project is open, the `saved` tree is unpacked into a private temporary folder. That is the
working copy: samples play from it and changes are computed against it. The `.gnote` file is written
only on save and on version-control actions, each in a single SQLite transaction.

The implementation is `crates/project/src/document.rs`, on top of the serializer in `folder.rs`.

## Plugins

Plugin binaries are not stored in the project. `ghostnote.lock` records what was used, and on open
Ghostnote lists anything this computer lacks in a **Missing plugins** window (also under
File > Project plugins…). Open-source plugins from
[`plugins/default-plugins.json`](../plugins/default-plugins.json), or pinned in the lock file with an
https URL and a SHA-256, can be downloaded with one click; the hash is checked before anything is
unpacked. The rest say what to install yourself. Channels stay in place and play as soon as their
plugin is found.

## Older projects

- **Folder projects** (a folder with `ghostnote.toml`, from versions that used Git):
  File > Import project folder turns one into a `.gnote` file. The folder is only read. Its Git
  history is not imported; the new file starts with one checkpoint.
