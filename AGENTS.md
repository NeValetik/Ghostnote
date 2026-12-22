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
cd site && npm install && npm run build   # writes site/dist (address from SITE_URL, default https://ghostnotedaw.com/)
cd ../ui && GHOSTNOTE_BASE=/preview/ VITE_DEMO=1 npm run build -- --outDir ../site/dist/preview --emptyOutDir
```

`.github/workflows/pages.yml` does both on every push to `main` and serves the demo at `/preview/`.

## Checks

```sh
cd ui && npx tsc -b                 # UI type-check
cd ui && npm run check-search       # everything is found by the command search
cargo check -p depeche-tauri        # Tauri crate; also validates tauri.conf.json and capabilities/
cargo test -p ghostnote-project     # .gnote project files + built-in version history
```

## Search (required for every change)

Everything the user can do or open must be found by the command search (Ctrl/Cmd+K). Guides and agents
(`ghostnote_app_actions`) use the same list, so what is missing there is missing for them too.

- **Keep it up to date.** When you add, rename, move or remove a feature, window, panel or setting, update its search
  entry in the same change: title, group, keywords, field ids, and any guide or `openDialog` call that uses the id.
- **Fill gaps.** If code you touch should be searchable and isn't, build that as part of the task, not as a TODO:
  - an action: a command in `ui/src/actions/appCommands.ts`. The menu or button runs the same handler;
  - a window: `defineDialog` with an `id`, listed in `dialogs` in `App.tsx`. Never render a dialog on its own;
  - a field inside a window: an entry in the dialog's `fields`, and `data-field` with the same id on its element;
  - a setting: an entry in `SETTINGS` or `SETTING_LINKS` (`ui/src/settings/settings.ts`). `SETTINGS` entries reach the
    search by themselves; a link is found through the window it opens;
  - a dock panel: an entry in `PANELS`, and in `SHOW`, in `appCommands.ts`.
- **Keywords** are in English and Russian: the words a user would type, not the names in the code.
- **What to leave out:** `hidden: true` for duplicates and steps that only make sense at one moment. Continuous
  gestures (dragging a note, turning a knob) need no entry of their own, but the window they are in does.
- Mark a command `userOnly: true` if it records or drops work that undo can't bring back, so agents can't run it.
- **Check it:** `npm run check-search` (from `ui/`) fails on missing Russian keywords, repeated ids, fields without an
  element and links that go nowhere. It can't tell that a new button has no command; that is up to you.
- **Before you finish,** open the search and find what you changed by its English and its Russian name, and run it.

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
- `npm run official-plugins` (from `ui/`) does the same for our own released plugins (TimurCravtov/GhostnotePlugins), at the
  versions chosen in `plugins/official-plugins.json`. `-- choose`, `-- update guitar`, `-- use guitar 1.0.0` and `-- keep guitar`
  change the choice. Your own builds are only replaced when you name the plugin.
- Ghostnote Guitar (`crates/guitar-vst`) is our own VST3. `npm run build-guitar` (from `ui/`) builds it into `plugins/vst3`; restart the app to load a new build.
  Its parameter ids and class id are saved in projects, so never change or reorder them.
  With it built, `cargo test -p ghostnote-cli -- --ignored` checks VST rendering through the MCP server.
- Ghostnote Orchestra (`crates/orchestra-vst`, `npm run build-orchestra`) is our other VST3, and the same rules apply: projects save
  parameter ids, the class id and an instrument's place in `MODELS`, so only add at the end. It uses nothing of the guitar's crate: each plugin is released on its own.
- To smoke-test a VST outside the app: `cargo run -p vst-host --example probe -- "plugins/vst3/Dexed.vst3"`.
- Plugin windows have one file per system in `crates/vst-host/src/editor`. CI opens the windows of real plugins on macOS and Linux
  and keeps pictures of them with the run. Look at those after a change there. To try one yourself, with the plugin's full path:
  `GHOSTNOTE_TEST_WINDOWS="<path>" cargo test -p vst-host --test plugin_windows`.

## GIT

If asked to commit, use conventional commits, do not add your attribution, use machine's git identity
