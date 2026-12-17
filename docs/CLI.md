# Command line and MCP

`ghostnote` is a command-line tool that renders, exports and checks Ghostnote projects without
opening the app. It needs no window and no sound card, so it works in scripts, in CI, and on a
server. It also runs an **MCP server**, so an AI agent can look inside a project and render it.

```bash
cargo run --release -p ghostnote-cli -- --help      # or build it and use the `ghostnote` binary
```

A *project* is a project folder (see [Git-native projects](GIT_NATIVE.md)), its `ghostnote.toml`,
or a legacy `.dsp` file.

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

Writing commands never replace a file silently: `render`, `stems` and `midi export` stop if the
output exists, unless you pass `--force`. Sample rates from 22 050 to 192 000 Hz are accepted
(default 44 100).

```bash
ghostnote validate ~/Music/my-song && ghostnote render ~/Music/my-song -o my-song.mp3 --kbps 320
ghostnote loudness ~/Music/my-song --json | jq .loudness.integrated_lufs
```

### What renders

Built-in instruments and effects, samplers (with the sample inside the project) and DSPF plugins
from the plugins folder render. **VST2 and VST3 plugins are not rendered by the command line
yet**: their channels are left out and listed as warnings, so a `validate` run tells you before
you render. Use the app to export a project that depends on them.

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
| `ghostnote_info` | reads |
| `ghostnote_validate` | reads |
| `ghostnote_loudness` | reads (renders in memory) |
| `ghostnote_plugins` | reads |
| `ghostnote_render` | writes one audio file |
| `ghostnote_stems` | writes a folder of WAV files |
| `ghostnote_midi_export` | writes one `.mid` file |
| `ghostnote_midi_import` | **changes the project folder** (adds a pattern and instruments) |
| `ghostnote_install_plugins` | downloads into the plugins folder (uses the network) |

Every tool takes `project`. Tools that write files refuse to replace one unless the call says
`overwrite: true`, and tool failures come back as `isError` results with a plain explanation.
The server has no access beyond what the user who started it has, so point it only at projects
you want an agent to touch.
