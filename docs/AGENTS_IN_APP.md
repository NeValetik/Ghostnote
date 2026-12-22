# Working with an agent

Claude Code, or another assistant that speaks the [Model Context Protocol](https://modelcontextprotocol.io),
can work in the project you have open. You see each change as it happens, and can undo it.

1. Open **Help > Agents…** (or search for "agents" with Ctrl/Cmd+K).
2. Under **Allow agents** choose **Look only** or **Can edit**. It is off until you do.
3. Under **Connect an agent** pick yours. Ghostnote shows the command or the settings entry before it adds it.
4. Start a new session of the agent and ask, for example: "Add a hi-hat that makes this beat less stiff".

Every change is one step in Edit history, named after the agent. **Undo agent changes** goes back to
your own last edit. Agents can't start a recording, or replace the project with a new one.

## Tools

| Tool | What it does |
| --- | --- |
| `ghostnote_app_state` | Reads the open project: channels, notes, playlist, effects |
| `ghostnote_app_edit` | Makes a list of changes as one undo step, or none of them if one is wrong |
| `ghostnote_app_compose` | Replaces the song with a new one (one undo step) |
| `ghostnote_app_listen` | Measures loudness; can also write a `.wav` or `.mp3` |
| `ghostnote_app_actions`, `ghostnote_app_run` | List and run the app's commands and windows |

The tools for project files, described in [CLI.md](CLI.md), are there too. They work without the app
and are not limited by **Allow agents**.

## How it is connected

The agent starts the Ghostnote program as `mcp --plugins <folder>`. That process does the slow work,
such as loading plugins, and reaches the window through a port that is open on this computer only,
and only while agents are allowed. The port and a new random secret are in `agents.json` in
Ghostnote's settings folder, which only you can read. If you change the song while an agent is
working, its change is made again on top of yours, never over it.

What an agent reads is sent to the service it runs on.
Moving the app to another folder breaks the connection; connect again from the same window.
