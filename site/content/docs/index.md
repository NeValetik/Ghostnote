Ghostnote is a free, open-source digital audio workstation. You sketch beats in a step sequencer, write
melodies in a piano roll, arrange patterns into a song and mix everything through a 14-insert mixer.
The engine is written in Rust, the interface is React in a Tauri shell, and you can bring your own
sounds with VST2/VST3 plugins or the open **DSPF** plugin format.

> **Status: early preview.** The core workflow works, but expect rough edges and breaking changes to
> project files and APIs.

## Start here

- **Just curious?** Open the [live demo](/preview/). It is the same interface running in your browser,
  with a mock backend and sound through WebAudio, so nothing is installed and nothing touches your disk.
- **Want the real thing?** See [Downloads](/downloads/) or [Install & run](/docs/getting-started/) to
  build it from source.
- **Coming from another DAW?** [Features](/docs/features/) lists what is in the box, and
  [Keyboard shortcuts](/docs/shortcuts/) gets your hands moving quickly.

## Going further

- [Plugin compatibility](/docs/plugins/): hosting VST3 and VST2, and the open-source synths you can
  fetch with one command.
- [Git-native projects](/docs/git-native/): the design for projects that behave like source code.
- [Plugin format (DSPF)](/docs/dspf/): write your own instrument or effect in Rust, C, C++, Zig or Nim.
- [Architecture](/docs/architecture/): how the workspace is laid out.
- [Contributing](/docs/contributing/): setup, checks and conventions.

Everything on this site is generated from the Markdown in the
[repository](https://github.com/TimurCravtov/Ghostnote), so the docs stay next to the code.
