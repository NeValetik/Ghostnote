# Ghostnote — agent notes

## Running the app

The main app is a Tauri 2 desktop shell (`crates/tauri-app`) around a React + Vite UI (`ui/`).
All commands below run from `ui/`.

First time only:

```sh
cd ui
npm install
```

### Desktop app (dev)

```sh
npm run tauri:dev
```

This starts the Vite dev server on `http://localhost:5173` and then builds and launches the Tauri window.
UI edits hot-reload. Rust edits make Tauri rebuild and restart the app.
`run-tauri.mjs` runs the Tauri CLI from `crates/tauri-app`, so you don't need to `cd` there.

### UI only, in a browser

```sh
npm run dev
```

Open `http://localhost:5173`. Outside Tauri, `src/bridge.ts` switches to a mock backend with a demo project and WebAudio previews.
Nothing touches the filesystem, and the window controls are hidden.
Use this mode for fast UI work and for headless screenshots.

### Production build

```sh
npm run build        # type-check + Vite build into ui/dist
npm run tauri:build  # bundled desktop installer
```

### Website (GitHub Pages)

`site/` is a small static generator for the public website (home, downloads, docs, about). Docs pages are built
from `README.md` sections, `docs/*.md` and `CONTRIBUTING.md`, so edit those, not generated HTML.

```sh
cd site && npm install && npm run build   # writes site/dist (base path from SITE_URL, default /Ghostnote/)
cd ../ui && GHOSTNOTE_BASE=/Ghostnote/preview/ VITE_DEMO=1 npm run build -- --outDir ../site/dist/preview --emptyOutDir
```

`.github/workflows/pages.yml` does both on every push to `main` and serves the demo at `/preview/`.

## Checks

```sh
cd ui && npx tsc -b                 # UI type-check
cargo check -p depeche-tauri        # Tauri crate; also validates tauri.conf.json and capabilities/
cargo test -p ghostnote-project     # .gnote project files + built-in version history
```

## Notes

- A project is a single `.gnote` file (SQLite) with built-in version history, no Git involved
  (`crates/project`, design in `docs/PROJECT_FORMAT.md`). The browser demo simulates Source Control.
- `cargo run` at the repo root runs `crates/app` (the egui frontend, which is the workspace default member), not the Tauri app.
- The window is frameless (`decorations: false`). The custom title bar is `ui/src/components/TopMenuBar.tsx` plus `WindowControls.tsx`.
  New window APIs need matching permissions in `crates/tauri-app/capabilities/default.json`.
- External DSPF plugins are loaded from `plugins/` (see `docs/DSPF_SPEC.md`).
- VST2/VST3 plugins are hosted by `crates/vst-host` and scanned from `plugins/vst3`, `plugins/vst2` and the system VST folders.
  `npm run fetch-plugins` (from `ui/`) downloads the open-source synths listed in `plugins/default-plugins.json`
  (checked against pinned sha256) into those folders. They're gitignored; don't commit plugin binaries.
- Ghostnote Guitar (`crates/guitar-vst`) is our own VST3. `npm run build-guitar` (from `ui/`) builds it into `plugins/vst3`; restart the app to load a new build.
  Its parameter ids and class id are saved in projects, so never change or reorder them.
  With it built, `cargo test -p ghostnote-cli -- --ignored` checks VST rendering through the MCP server.
- To smoke-test a VST outside the app: `cargo run -p vst-host --example probe -- "plugins/vst3/Dexed.vst3"`.

## GIT

If asked to commit, use conventional commits, do not add your attribution, use machine's git identity
