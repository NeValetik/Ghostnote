import React, { useEffect, useRef, useState } from "react";

import { openAbout } from "./AboutDialog";
import {
  Play,
  Pause,
  Square,
  Circle,
  Sliders,
  Grid3X3,
  Music,
  ListMusic,
  PanelLeft,
  Keyboard,
  Timer,
  SlidersHorizontal,
} from "lucide-react";
import type { ExportFormat, PluginDescriptor, Project, Telemetry, WorkspaceView } from "../types";
import { DEMO_SONGS, type DemoSongId } from "../bridge";
import { Knob } from "./Knob";
import { WindowControls } from "./WindowControls";

/** Project title: looks like a text field at rest, edits in place on click. Enter saves, Esc cancels. */
const ProjectNameField: React.FC<{ name: string; onRename: (name: string) => void }> = ({ name, onRename }) => {
  const [draft, setDraft] = useState(name);
  useEffect(() => setDraft(name), [name]);
  const commit = () => {
    const clean = draft.trim();
    if (clean && clean !== name) onRename(clean);
    else setDraft(name);
  };
  return (
    <input
      className="tb-project"
      value={draft}
      maxLength={80}
      spellCheck={false}
      title="Rename project"
      aria-label="Project name"
      onChange={(e) => setDraft(e.target.value)}
      onFocus={(e) => e.currentTarget.select()}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") e.currentTarget.blur();
        else if (e.key === "Escape") {
          setDraft(name);
          e.currentTarget.blur();
        }
        e.stopPropagation();
      }}
    />
  );
};

interface TopMenuBarProps {
  project: Project;
  plugins: PluginDescriptor[];
  telemetryRef: React.MutableRefObject<Telemetry>;
  isPlaying: boolean;
  view: WorkspaceView;
  showBrowser: boolean;
  showRack: boolean;
  showEditor: boolean;
  showMixer: boolean;
  showDeviceRack: boolean;
  showGit: boolean;
  onToggleGit: () => void;
  showMeters: boolean;
  onToggleMeters: () => void;
  qwertyEnabled: boolean;
  onSetHint: (text: string) => void;
  onTogglePlay: () => void;
  onStop: () => void;
  onBpmChange: (bpm: number) => void;
  onRenameProject: (name: string) => void;
  onMasterVolumeChange: (vol: number) => void;
  onMetronomeToggle: () => void;
  onClonePattern: () => void;
  onClearPattern: () => void;
  onAddChannel: (pluginId: string) => void;
  /** Opens the "Get free plugins" window (desktop app only). */
  onGetPlugins?: () => void;
  onNewProject: () => void;
  onLoadStarter: () => void;
  /** Browser demo only: load one of the bundled demo songs. */
  onLoadDemo?: (id: DemoSongId) => void;
  onImportMidi: () => void;
  onExportMidi: (patternOnly: boolean) => void;
  /** Desktop app: projects as `.gnote` files. Absent in the browser demo. */
  onNewProjectFile?: () => void;
  onOpenProjectFile?: () => void;
  onSaveProjectFile?: () => void;
  onSaveProjectFileAs?: () => void;
  onSaveVersion?: () => void;
  onShowVersions?: () => void;
  onImportProjectFolder?: () => void;
  /** Checks the open project for plugins this computer lacks. */
  onCheckProjectPlugins?: () => void;
  /** Opens the export dialog with this format chosen. */
  onExport: (format: ExportFormat) => void;
  /** Song mode plays the arrangement; pattern mode loops the current pattern. */
  songMode: boolean;
  onSetSongMode: (song: boolean) => void;
  onRescanPlugins: () => void;
  onPluginFolders?: () => void;
  onSetView: (view: WorkspaceView) => void;
  /** Which editor fills the main pane: the arrangement or the piano roll. */
  editorMode: "playlist" | "roll" | null;
  onSetEditorMode: (mode: "playlist" | "roll") => void;
  onToggleBrowser: () => void;
  onToggleRack: () => void;
  onToggleEditor: () => void;
  onToggleMixer: () => void;
  onToggleDeviceRack: () => void;
  onResetLayout: () => void;
  onToggleQwerty: () => void;
}

type OpenMenu = "file" | "edit" | "add" | "plugins" | "view" | "help" | null;

const SCOPE_W = 120;
const SCOPE_H = 28;

export const TopMenuBar: React.FC<TopMenuBarProps> = ({
  project,
  plugins,
  telemetryRef,
  isPlaying,
  view,
  showBrowser,
  showRack,
  showEditor,
  showMixer,
  showDeviceRack,
  showGit,
  onToggleGit,
  showMeters,
  onToggleMeters,
  qwertyEnabled,
  onSetHint,
  onTogglePlay,
  onStop,
  onBpmChange,
  onRenameProject,
  onMasterVolumeChange,
  onMetronomeToggle,
  onClonePattern,
  onClearPattern,
  onAddChannel,
  onGetPlugins,
  onNewProject,
  onLoadStarter,
  onLoadDemo,
  onImportMidi,
  onExportMidi,
  onNewProjectFile,
  onOpenProjectFile,
  onSaveProjectFile,
  onSaveProjectFileAs,
  onSaveVersion,
  onShowVersions,
  onImportProjectFolder,
  onCheckProjectPlugins,
  onExport,
  songMode,
  onSetSongMode,
  onRescanPlugins,
  onPluginFolders,
  onSetView,
  editorMode,
  onSetEditorMode,
  onToggleBrowser,
  onToggleRack,
  onToggleEditor,
  onToggleMixer,
  onToggleDeviceRack,
  onResetLayout,
  onToggleQwerty,
}) => {
  const [openMenu, setOpenMenu] = useState<OpenMenu>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const scopeCanvasRef = useRef<HTMLCanvasElement>(null);
  const timeRef = useRef<HTMLSpanElement>(null);
  const bpmDragRef = useRef<{ startY: number; startBpm: number } | null>(null);

  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        setOpenMenu(null);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpenMenu(null);
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, []);

  // Position readout + compact scope with smoothed level bars.
  useEffect(() => {
    let raf = 0;
    let peakL = 0;
    let peakR = 0;
    let glow = 0;

    const draw = () => {
      const t = telemetryRef.current;
      peakL = Math.max(t.peak_left, peakL * 0.9);
      peakR = Math.max(t.peak_right, peakR * 0.9);
      glow += ((t.is_playing ? 1 : 0) - glow) * 0.08;

      if (timeRef.current) {
        const step = t.playhead_step;
        const bar = Math.floor(step / 16) + 1;
        const beat = Math.floor((step % 16) / 4) + 1;
        const tick = Math.floor((step % 4) * 24);
        timeRef.current.textContent = `${bar}:${String(beat).padStart(2, "0")}:${String(tick).padStart(2, "0")}`;
      }

      const canvas = scopeCanvasRef.current;
      const ctx = canvas?.getContext("2d");
      if (canvas && ctx) {
        const dpr = window.devicePixelRatio || 1;
        if (canvas.width !== SCOPE_W * dpr) {
          canvas.width = SCOPE_W * dpr;
          canvas.height = SCOPE_H * dpr;
        }
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        const w = SCOPE_W;
        const h = SCOPE_H;
        ctx.clearRect(0, 0, w, h);

        const scopeW = w - 18;
        const mid = h / 2;
        const samples = t.scope;

        ctx.strokeStyle = "rgba(255,255,255,0.08)";
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.moveTo(6, Math.floor(mid) + 0.5);
        ctx.lineTo(scopeW, Math.floor(mid) + 0.5);
        ctx.stroke();

        if (samples.length > 1) {
          // Interpolate between idle grey and accent as playback fades in/out.
          const r = Math.round(90 + (178 - 90) * glow);
          const g = Math.round(90 + (168 - 90) * glow);
          const b = Math.round(102 + (242 - 102) * glow);
          ctx.strokeStyle = `rgb(${r},${g},${b})`;
          ctx.lineWidth = 1.2;
          ctx.lineJoin = "round";
          ctx.beginPath();
          for (let i = 0; i < samples.length; i++) {
            const x = 6 + (i / (samples.length - 1)) * (scopeW - 6);
            const y = mid - Math.max(-1, Math.min(1, samples[i])) * (h * 0.38);
            if (i === 0) ctx.moveTo(x, y);
            else ctx.lineTo(x, y);
          }
          ctx.stroke();
        }

        const drawBar = (x: number, level: number) => {
          const barH = h - 10;
          ctx.fillStyle = "#2f2f2f";
          ctx.beginPath();
          ctx.roundRect(x, 5, 3, barH, 1.5);
          ctx.fill();
          const filled = Math.min(1, level) * barH;
          if (filled > 0.5) {
            ctx.fillStyle = level > 0.92 ? "#d9a7a2" : "#9486e8";
            ctx.beginPath();
            ctx.roundRect(x, 5 + barH - filled, 3, filled, 1.5);
            ctx.fill();
          }
        };
        drawBar(w - 12, peakL);
        drawBar(w - 7, peakR);
      }

      raf = requestAnimationFrame(draw);
    };

    raf = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(raf);
  }, [telemetryRef]);

  const run = (fn: () => void) => () => {
    fn();
    setOpenMenu(null);
  };

  const menus: [Exclude<OpenMenu, null>, string][] = [
    ["file", "File"],
    ["edit", "Edit"],
    ["add", "Add"],
    ["plugins", "Plugins"],
    ["view", "View"],
    ["help", "Help"],
  ];

  const renderMenu = (id: OpenMenu) => {
    switch (id) {
      case "file":
        return (
          <>
            {onNewProjectFile && (
              <>
                <button onClick={run(onNewProjectFile)}>
                  <span>New project…</span>
                </button>
                <button onClick={run(onOpenProjectFile ?? (() => {}))}>
                  <span>Open project…</span>
                  <span className="menu-meta">.gnote</span>
                </button>
                <button onClick={run(onSaveProjectFile ?? (() => {}))}>
                  <span>Save</span>
                  <span className="menu-meta">Ctrl+S</span>
                </button>
                <button onClick={run(onSaveVersion ?? (() => {}))}>
                  <span>Save version…</span>
                </button>
                <button onClick={run(onShowVersions ?? (() => {}))}>
                  <span>Version history</span>
                </button>
                <button onClick={run(onSaveProjectFileAs ?? (() => {}))}>
                  <span>Save as…</span>
                </button>
                <button onClick={run(onImportProjectFolder ?? (() => {}))}>
                  <span>Import project folder…</span>
                </button>
                {onCheckProjectPlugins && (
                  <button onClick={run(onCheckProjectPlugins)}>
                    <span>Project plugins…</span>
                  </button>
                )}
                <div className="menu-sep" />
              </>
            )}
            <button onClick={run(onNewProject)}>
              <span>{onNewProjectFile ? "New unsaved project" : "New project"}</span>
            </button>
            <button onClick={run(onLoadStarter)}>Load starter beat</button>
            {onLoadDemo && (
              <>
                <div className="menu-sep" />
                <div className="menu-label">Demo songs</div>
                {DEMO_SONGS.map((song) => (
                  <button key={song.id} onClick={run(() => onLoadDemo(song.id))}>
                    <span>{song.title}</span>
                    <span className="menu-meta">{song.meta}</span>
                  </button>
                ))}
              </>
            )}
            <div className="menu-sep" />
            <button onClick={run(onImportMidi)}>
              <span>Import MIDI…</span>
              <span className="menu-meta">.mid</span>
            </button>
            <div className="menu-sep" />
            <div className="menu-label">Export song</div>
            <button onClick={run(() => onExport("wav"))}>
              <span>As WAV…</span>
              <span className="menu-meta">lossless</span>
            </button>
            <button onClick={run(() => onExport("mp3"))}>
              <span>As MP3…</span>
              <span className="menu-meta">128–320 kbps</span>
            </button>
            <button onClick={run(() => onExport("stems"))}>
              <span>As stems…</span>
              <span className="menu-meta">one WAV per mixer track</span>
            </button>
            <button onClick={run(() => onExportMidi(false))}>
              <span>As MIDI…</span>
              <span className="menu-meta">whole song</span>
            </button>
            <button onClick={run(() => onExportMidi(true))}>
              <span>Current pattern as MIDI…</span>
              <span className="menu-meta">.mid</span>
            </button>
          </>
        );
      case "edit":
        return (
          <>
            <button onClick={run(onClonePattern)}>Clone pattern</button>
            <button onClick={run(onClearPattern)}>Clear pattern</button>
          </>
        );
      case "add":
        return (
          <>
            {plugins.map((p) => (
              <button key={p.id} onClick={run(() => onAddChannel(p.id))}>
                <span>{p.name}</span>
                <span className="menu-meta">{p.format === "builtin" ? "" : p.format.toUpperCase()}</span>
              </button>
            ))}
            <div className="menu-sep" />
            {onGetPlugins && <button onClick={run(onGetPlugins)}>Get free plugins…</button>}
            <button onClick={run(onRescanPlugins)}>Rescan plugins</button>
          </>
        );
      case "plugins":
        return (
          <>
            {onGetPlugins && <button onClick={run(onGetPlugins)}>Get free plugins…</button>}
            {onPluginFolders && (
              <button onClick={run(onPluginFolders)}>
                <span>Plugin folders…</span>
                <span className="menu-meta">where plugins are searched</span>
              </button>
            )}
            <button onClick={run(onRescanPlugins)}>Rescan plugins</button>
            {onCheckProjectPlugins && (
              <>
                <div className="menu-sep" />
                <button onClick={run(onCheckProjectPlugins)}>Project plugins…</button>
              </>
            )}
          </>
        );
      case "view":
        return (
          <>
            <button className={view === "studio" ? "active" : ""} onClick={run(() => onSetView("studio"))}>
              <span>Studio</span>
              <span className="menu-meta">F5</span>
            </button>
            <button className={view === "rack" ? "active" : ""} onClick={run(() => onSetView("rack"))}>
              <span>Channel rack</span>
              <span className="menu-meta">F6</span>
            </button>
            <button className={view === "roll" ? "active" : ""} onClick={run(() => onSetView("roll"))}>
              <span>Piano roll</span>
              <span className="menu-meta">F7</span>
            </button>
            <div className="menu-sep" />
            <button onClick={run(onToggleMixer)}>
              <span>Mixer</span>
              <span className={`menu-check ${showMixer ? "on" : ""}`} />
            </button>
            <button onClick={run(onToggleBrowser)}>
              <span>Browser</span>
              <span className={`menu-check ${showBrowser ? "on" : ""}`} />
            </button>
            <button onClick={run(onToggleRack)}>
              <span>Channel rack window</span>
              <span className={`menu-check ${showRack ? "on" : ""}`} />
            </button>
            <button onClick={run(onToggleEditor)}>
              <span>Playlist / Piano roll window</span>
              <span className={`menu-check ${showEditor ? "on" : ""}`} />
            </button>
            <button onClick={run(onToggleDeviceRack)}>
              <span>Synth controls</span>
              <span className={`menu-check ${showDeviceRack ? "on" : ""}`} />
            </button>
            <button onClick={run(onToggleGit)}>
              <span>Source control</span>
              <span className="menu-meta">Ctrl+Shift+G</span>
              <span className={`menu-check ${showGit ? "on" : ""}`} />
            </button>
            <button onClick={run(onToggleMeters)}>
              <span>Meters (loudness, spectrum)</span>
              <span className={`menu-check ${showMeters ? "on" : ""}`} />
            </button>
            <button onClick={run(onResetLayout)}>
              <span>Reset window layout</span>
            </button>
            <div className="menu-sep" />
            <button onClick={run(onToggleQwerty)}>
              <span>Computer keyboard</span>
              <span className={`menu-check ${qwertyEnabled ? "on" : ""}`} />
            </button>
            <button onClick={run(onMetronomeToggle)}>
              <span>Metronome</span>
              <span className={`menu-check ${project.metronome ? "on" : ""}`} />
            </button>
          </>
        );
      case "help":
        return (
          <>
            <button
              onClick={run(() =>
                onSetHint("Space play · F5 studio · F6 rack · F7 piano roll · F9 mixer · Alt+F8 browser · [ ] octave")
              )}
            >
              Keyboard shortcuts
            </button>
            <button onClick={run(() => openAbout("news"))}>What's new</button>
            <button onClick={run(() => openAbout("about"))}>About Ghostnote</button>
          </>
        );
      default:
        return null;
    }
  };

  return (
    <header className="topbar" ref={menuRef} data-tauri-drag-region>
      <div className="tb-left" data-tauri-drag-region>
        <img src={`${import.meta.env.BASE_URL}logo.png`} alt="" className="tb-logo" draggable={false} data-tauri-drag-region />
        <ProjectNameField name={project.name} onRename={onRenameProject} />
        <nav className="tb-menus">
          {menus.map(([id, label]) => (
            <div className="tb-menu-item" key={id}>
              <button
                className={`tb-menu-btn ${openMenu === id ? "open" : ""}`}
                onClick={() => setOpenMenu(openMenu === id ? null : id)}
                onMouseEnter={() => openMenu && setOpenMenu(id)}
              >
                {label}
              </button>
              {openMenu === id && <div className="dropdown">{renderMenu(id)}</div>}
            </div>
          ))}
        </nav>
      </div>

      <div className="tb-center">
        <div className="seg mode-switch" title="Play the current pattern or the whole song (L)">
          <button className={!songMode ? "active" : ""} onClick={() => onSetSongMode(false)}>
            PAT
          </button>
          <button className={songMode ? "active" : ""} onClick={() => onSetSongMode(true)}>
            SONG
          </button>
        </div>

        <div className="transport">
          <button
            className={`tr-btn play ${isPlaying ? "active" : ""}`}
            onClick={onTogglePlay}
            title="Play / Pause (Space)"
          >
            {isPlaying ? <Pause size={13} fill="currentColor" /> : <Play size={13} fill="currentColor" />}
          </button>
          <button className="tr-btn" onClick={onStop} title="Stop">
            <Square size={11} fill="currentColor" />
          </button>
          <button className="tr-btn rec" onClick={() => onSetHint("Recording is not available yet")} title="Record">
            <Circle size={10} fill="currentColor" />
          </button>
        </div>

        <div
          className="tr-readout bpm"
          onPointerDown={(e) => {
            e.currentTarget.setPointerCapture(e.pointerId);
            bpmDragRef.current = { startY: e.clientY, startBpm: project.bpm };
          }}
          onPointerMove={(e) => {
            if (!bpmDragRef.current) return;
            onBpmChange(Math.round(bpmDragRef.current.startBpm + (bpmDragRef.current.startY - e.clientY) * 0.4));
          }}
          onPointerUp={() => {
            bpmDragRef.current = null;
          }}
          onWheel={(e) => onBpmChange(Math.round(project.bpm + (e.deltaY < 0 ? 1 : -1)))}
          title="Tempo — drag or scroll"
        >
          <span className="num">{project.bpm.toFixed(0)}</span>
          <span className="unit">BPM</span>
        </div>

        <div className="tr-readout time" title="Position (bar:beat:tick)">
          <span className="num" ref={timeRef}>
            1:01:00
          </span>
        </div>

        <canvas
          ref={scopeCanvasRef}
          className="tr-scope"
          style={{ width: SCOPE_W, height: SCOPE_H }}
        />
      </div>

      <div className="tb-right" data-tauri-drag-region>
        <div className={`view-switch ${editorMode ? `at-${editorMode}` : "none"}`}>
          <span className="view-switch-pill" />
          <button
            className={editorMode === "playlist" ? "active" : ""}
            onClick={() => onSetEditorMode("playlist")}
            title="Composition (F5)"
          >
            <ListMusic size={13} />
            <span className="view-switch-label">Compose</span>
          </button>
          <button
            className={editorMode === "roll" ? "active" : ""}
            onClick={() => onSetEditorMode("roll")}
            title="Piano roll (F7)"
          >
            <Music size={13} />
            <span className="view-switch-label">Piano roll</span>
          </button>
        </div>

        <span className="tb-sep" />

        <button
          className={`icon-btn ${qwertyEnabled ? "active" : ""}`}
          onClick={onToggleQwerty}
          title="Computer keyboard as piano"
        >
          <Keyboard size={14} />
        </button>
        <button
          className={`icon-btn ${project.metronome ? "active" : ""}`}
          onClick={onMetronomeToggle}
          title="Metronome"
        >
          <Timer size={14} />
        </button>

        <span className="tb-sep" />

        <button
          className={`icon-btn ${showBrowser ? "active" : ""}`}
          onClick={onToggleBrowser}
          title="Browser (Alt+F8)"
        >
          <PanelLeft size={14} />
        </button>
        <button
          className={`icon-btn ${view === "rack" ? "active" : ""}`}
          onClick={() => onSetView(view === "rack" ? "studio" : "rack")}
          title="Channel rack (F6)"
        >
          <Grid3X3 size={14} />
        </button>
        <button
          className={`icon-btn ${showMixer ? "active" : ""}`}
          onClick={onToggleMixer}
          title="Mixer (F9)"
        >
          <Sliders size={14} />
        </button>
        <button
          className={`icon-btn ${showDeviceRack ? "active" : ""}`}
          onClick={onToggleDeviceRack}
          title="Synth controls"
        >
          <SlidersHorizontal size={14} />
        </button>

        <div className="tb-vol" title="Master volume">
          <span className="tb-vol-lbl">OUT</span>
          <Knob
            value={project.master_volume}
            min={0}
            max={1.25}
            defaultValue={0.85}
            size={24}
            automation={{ kind: "master_volume" }}
            onChange={onMasterVolumeChange}
            onHint={(h) => onSetHint(h || `Master ${Math.round(project.master_volume * 100)}%`)}
          />
        </div>

        <WindowControls />
      </div>
    </header>
  );
};
