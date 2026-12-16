# Depeche Studio — agent notes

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

## Checks

```sh
cd ui && npx tsc -b                 # UI type-check
cargo check -p depeche-tauri        # Tauri crate; also validates tauri.conf.json and capabilities/
```

## Notes

- `cargo run` at the repo root runs `crates/app` (the egui frontend, which is the workspace default member), not the Tauri app.
- The window is frameless (`decorations: false`). The custom title bar is `ui/src/components/TopMenuBar.tsx` plus `WindowControls.tsx`.
  New window APIs need matching permissions in `crates/tauri-app/capabilities/default.json`.
- External DSPF plugins are loaded from `plugins/` (see `docs/DSPF_SPEC.md`).
- VST2/VST3 plugins are hosted by `crates/vst-host` and scanned from `plugins/vst3`, `plugins/vst2` and the system VST folders.
  `npm run fetch-plugins` (from `ui/`) downloads the open-source synths listed in `plugins/default-plugins.json`
  (checked against pinned sha256) into those folders. They're gitignored; don't commit plugin binaries.
- To smoke-test a VST outside the app: `cargo run -p vst-host --example probe -- "plugins/vst3/Dexed.vst3"`.

## GIT

If asked to commit, use conventional commits, do not add your attribution, use machine's git identity
