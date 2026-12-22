# Command line and MCP

`ghostnote` is a command-line tool that renders, exports and checks Ghostnote projects without
opening the app. It needs no window and no sound card, so it works in scripts, in CI, and on a
server. It also runs an **MCP server**, so an AI agent can look inside a project and render it.

```bash
cargo run --release -p ghostnote-cli -- --help      # or build it and use the `ghostnote` binary
```

A *project* is a `.gnote` file (see [Project files](PROJECT_FORMAT.md)), or an older project folder or its `ghostnote.toml`.

## Commands

| Command | What it does |
| --- | --- |
| `ghostnote info <project>` | Tempo, channels and their plugins, patterns, song length, automation |
| `ghostnote validate <project>` | Checks that the project loads and everything it uses can be played. Exits 1 on errors |
| `ghostnote render <project> -o song.wav` | Renders the arrangement. `.wav` (`--bits 16\|24\|32`) or `.mp3` (`--kbps 128…320`) |
| `ghostnote stems <project> -o stems/` | One WAV per mixer track, all the same length |
| `ghostnote loudness <project>` | Integrated, momentary and short-term LUFS and the peak, without writing a file |
| `ghostnote midi export <project> -o song.mid` | The song, or one pattern with `--pattern 2`, as a MIDI file |
| `ghostnote midi import <project> take.mid` | Adds a MIDI file as a new pattern and saves the project (`--dry-run` only shows it) |
| `ghostnote plugins <project>` | Lists the plugins the project needs and whether each can be downloaded. Exits 1 if any is missing |
| `ghostnote install <project> [ids…]` | Downloads missing open-source plugins; each is checked against a pinned SHA-256 |
| `ghostnote mcp` | Runs the MCP server on standard input and output |

Options that work with every command:

- `--json` prints machine-readable JSON instead of text.
- `-q, --quiet` hides the progress line.
- `--plugins-dir <dir>` (or `GHOSTNOTE_PLUGINS`) is the folder with DSPF plugins and VSTs. Default: `plugins`.
- Folders added in the app under Plugins > Plugin folders… are searched too. They are saved one per line in
  `plugin-folders.txt` in the per-user settings folder (`%APPDATA%\Ghostnote`, `~/Library/Application Support/Ghostnote`
  or `~/.config/ghostnote`), which you can edit by hand. `GHOSTNOTE_CONFIG_DIR` points elsewhere.

Writing commands never replace a file silently: `render`, `stems` and `midi export` stop if the
output exists, unless you pass `--force`. Sample rates from 22 050 to 192 000 Hz are accepted
(default 44 100).

```bash
ghostnote validate ~/Music/my-song && ghostnote render ~/Music/my-song -o my-song.mp3 --kbps 320
ghostnote loudness ~/Music/my-song --json | jq .loudness.integrated_lufs
```

### What renders

Everything a project uses: built-in instruments and effects, samplers (with the sample inside the
project), DSPF plugins from the plugins folder, and VST2 and VST3 plugins. A plugin that is not
installed or does not load is left out and listed as a warning; `validate` names the ones that are
not installed before you render.

VSTs run inside the `ghostnote` process, without a window, set to the parameter values saved in the
project. Two things follow. Settings a plugin keeps outside its parameters (a loaded sample or amp
model, for example) are at their defaults, and a plugin that crashes takes the command, or the MCP
server, down with it. Some plugins print messages while loading; those go to standard error, so
`--json` output and the MCP protocol stay clean.

## MCP server

`ghostnote mcp` speaks the [Model Context Protocol](https://modelcontextprotocol.io) over standard
input and output (one JSON message per line), so any MCP client can start it as a local server.

```json
{
  "mcpServers": {
    "ghostnote": { "command": "ghostnote", "args": ["mcp"] }
  }
}
```

For Claude Code: `claude mcp add ghostnote -- ghostnote mcp`.

| Tool | Reads or writes |
| --- | --- |
| `ghostnote_instruments` | reads (no `project`) |
| `ghostnote_plugin` | reads (takes `plugin`, no `project`): one plugin's presets, parameters and their choices |
| `ghostnote_compose` | **creates a project** (and optionally one audio file) |
| `ghostnote_info` | reads |
| `ghostnote_validate` | reads |
| `ghostnote_loudness` | reads (renders in memory) |
| `ghostnote_plugins` | reads |
| `ghostnote_render` | writes one audio file |
| `ghostnote_stems` | writes a folder of WAV files |
| `ghostnote_midi_export` | writes one `.mid` file |
| `ghostnote_midi_import` | **changes the project** (adds a pattern and instruments) |
| `ghostnote_install_plugins` | downloads into the plugins folder (uses the network) |

Every tool but `ghostnote_instruments` and `ghostnote_plugin` takes `project`. Tools that write files refuse to replace one unless the call says
`overwrite: true`, and tool failures come back as `isError` results with a plain explanation.
The server has no access beyond what the user who started it has, so point it only at projects
you want an agent to touch.

The `ghostnote_app_*` tools work on the project open in the app instead; see
[AGENTS_IN_APP.md](AGENTS_IN_APP.md).

### Writing a song with an agent

An agent can compose without opening the app: ask `ghostnote_instruments` what exists, then send the
whole song to `ghostnote_compose`. The description *is* the song, so to change it send it again with
`overwrite: true`. Add `render_to` to get a `.wav` or `.mp3` in the same call and read back the loudness.

```json
{
  "project": "song.gnote",
  "render_to": "song.wav",
  "bpm": 96,
  "channels": [
    { "name": "Guitar", "instrument": "pluck", "params": { "Brightness": 65 },
      "effects": [{ "plugin": "reverb", "params": { "Mix": 20 } }] },
    { "name": "Bass",   "instrument": "pluck", "params": { "Brightness": 18, "Tone": 1400 } },
    { "name": "Kick",   "instrument": "kick" },
    { "name": "Crash",  "sample": "DS FX 02 - Crash Dark" }
  ],
  "patterns": [
    { "name": "Verse", "bars": 2,
      "notes": [
        { "channel": "Guitar", "pitch": ["E3", "B3", "E4"], "start": 0, "length": 8, "strum": 0.4 },
        { "channel": "Bass",   "pitch": "E2", "start": 0, "length": 16 }
      ],
      "hits": { "Kick": "x...x...x...x..." } }
  ],
  "arrangement": [{ "pattern": "Verse", "bar": 0, "bars": 8 }]
}
```

- **Time** is in 16th notes inside a pattern (4 = a beat, 16 = a bar) and in bars on the arrangement.
  A pattern is 1 to 4 bars; repeat it, or loop it for longer, on the arrangement.
- **Audio clips.** A recording of any length, such as a vocal, is a `sample` channel placed on the
  arrangement by name: `{ "channel": "Vocal", "bar": 8 }`. It plays once at its own speed. `offset` starts it
  that many bars into the file and `bars` cuts it short, so one file can be split into several clips.
- **Pitch** is a MIDI number or a name such as `E3`, `F#4`, `Bb2` (C4 = 60). A list makes a chord, and
  `strum` spreads its notes by that many 16ths.
- **Hits** are for drums: a string with one character per 16th note (`x` hit, `X` accent, `o` ghost,
  `.` rest) that repeats to fill the pattern, or a list of step numbers.
- **Sounds** are found by id (`org.depeche.pluck`), by name (`Ghostnote Pluck`), or by the end of the id
  (`pluck`). `sample` takes a path or part of a name from the sample pack in `packs/` (or `GHOSTNOTE_SAMPLES`).
- **Parameters** are set by name in the unit `ghostnote_instruments` lists. Mistakes come back as plain
  messages that say what was wrong and what the choices are, such as the parameter names of that plugin.
  Parameters listed with `choices` take one of them by name.
- **Vocals.** Put `Ghostnote Tune` on a sung `sample` to correct its pitch
  (`"params": { "Key": "A", "Scale": "Minor", "Speed": 30 }`), and shape it with `Vocal Strip`, `De-Esser`,
  `Noise Gate`, `Vocal Doubler` and `Ghostnote Harmony`. [Recording and vocals](RECORDING.md) explains them.
- **Effects** take an optional `mix` from 0 to 1 (default 1): how much of the effect is heard, the same
  for every effect, like the mix knob on a slot in a mixer. `0` is the untouched signal.
- **VSTs** are named like built-in instruments and effects. Ask `ghostnote_plugin` what one offers, then
  start from a `preset` and change `params`. Write values as the plugin does (`"Amp": "Crunch"`,
  `"Amp Gain": "65"`), or as a number from 0 to 1 across the whole range. Presets work for plugins that
  list them to their host; many only show them in their own window.
- **Guitar.** [Ghostnote Guitar](GUITAR.md) plays electric, acoustic and bass guitars and strums chords
  by itself, so it needs no `strum`. Without it, the built-in `pluck` works for guitar and bass: raise
  Drive for an electric sound.
- **Buses.** Channels with the same `bus` share one mixer track, its volume and its effects, such as a
  drum kit behind one compressor. A bus also saves tracks: the mixer has 16.
- **Humanize** (0 to 1, per channel) moves every note a little in time and strength, by up to 15% of a
  16th note and 15% of its velocity at 1. The same song always comes out the same.
- **Automation** moves a volume, a pan or a parameter of an instrument. `points` are
  `[bars after "bar", value]` pairs; `shape` is `linear`, `smooth` or `step`. The names `volume` and `pan`
  always mean the channel's own. After its last point a value stays where it is.

Together, for a band:

```json
{
  "channels": [
    { "name": "Guitar", "instrument": "Ghostnote Guitar", "preset": "Crunch Rhythm", "humanize": 0.4,
      "params": { "Amp Gain": "58", "Soft Notes Palm Muted": "On" } },
    { "name": "Kick",  "sample": "Kick 09", "bus": "Drums", "humanize": 0.3 },
    { "name": "Snare", "sample": "Snare 04", "bus": "Drums", "humanize": 0.3 }
  ],
  "buses": [{ "name": "Drums", "volume": 0.9, "effects": [{ "plugin": "compressor", "mix": 0.6 }] }],
  "automation": [
    { "bus": "Drums", "shape": "step", "points": [[0, 0.7], [8, 0.95]] },
    { "channel": "Guitar", "param": "Reverb Mix", "bar": 8, "points": [[0, "5"], [2, "40"]] }
  ]
}
```
