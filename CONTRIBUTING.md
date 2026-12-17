# Contributing to Ghostnote

Thanks for wanting to help! Ghostnote is an early preview (`0.0.1`), so bug reports, ideas and pull
requests are all very welcome. Please read our [Code of Conduct](CODE_OF_CONDUCT.md) first; it
applies to every space around the project.

## Ways to contribute

- **Report a bug** or **suggest a feature** with the [issue templates](https://github.com/TimurCravtov/Ghostnote/issues/new/choose).
- **Fix something** from the issue list. Issues labelled `good first issue` are a gentle start.
- **Write a plugin** with the open [DSPF format](docs/DSPF_SPEC.md).
- **Improve the docs**, including this file and the README.

For anything bigger than a small fix, please open an issue first so we can agree on the approach
before you spend time on it.

## Setting up

You need [Rust](https://rustup.rs) (stable) and [Node.js](https://nodejs.org) 18 or newer. On Linux,
install the [Tauri system dependencies](https://v2.tauri.app/start/prerequisites/) too.

```bash
git clone https://github.com/TimurCravtov/Ghostnote.git
cd Ghostnote/ui
npm install
npm run tauri:dev     # desktop app with hot reload
```

For interface work you can skip the desktop shell and the audio engine entirely:

```bash
cd ui
npm run dev           # http://localhost:5173, runs against a mock backend
```

## Before you open a pull request

Run the checks that CI-style review will look at:

```bash
cd ui && npx tsc -b            # type-check the interface
cd ui && npm run build         # production build
cargo check -p depeche-tauri   # Tauri crate, tauri.conf.json and capabilities
```

If you touched the interface, please attach a screenshot or short recording to the pull request.

## Project layout

| Path | What lives there |
| --- | --- |
| `ui/` | React + Vite interface and the dockable window manager |
| `crates/tauri-app` | Tauri 2 desktop shell, the main app |
| `crates/engine` | Real-time audio engine, sequencer, project model |
| `crates/dspf-api`, `crates/dspf-host` | Plugin format SDK and loader |
| `crates/plugins-builtin` | Built-in instruments and effects |
| `crates/vst-host` | VST2 / VST3 hosting |

## Conventions

- **Commits** follow [Conventional Commits](https://www.conventionalcommits.org): `feat:`, `fix:`,
  `docs:`, `style:`, `refactor:`, `chore:`. Keep the subject short and in the imperative.
- **Branches**: branch from `main`, one topic per branch, and keep pull requests focused.
- **Rust**: format with `cargo fmt` and keep `cargo check` free of new warnings. Nothing on the audio
  thread may allocate, lock or block.
- **TypeScript**: strict mode is on. Match the style of the surrounding code and prefer small
  components.
- **Plugin binaries are never committed.** Third-party plugins are fetched by
  `npm run fetch-plugins` and are gitignored.
- **Design**: the interface uses neutral greys (R = G = B). The violet accent is for live state such
  as playback, not for decoration.

## Licensing

Ghostnote is dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE). Unless you say
otherwise, any contribution you submit for inclusion is licensed under those same terms, without
additional conditions.
