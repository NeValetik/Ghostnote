import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { DEMO_SONGS, dawBridge, isTauri, type DemoSongId } from "./bridge";
import { isInstrumentPlugin } from "./pluginKind";
import { AutomationMenuProvider } from "./automationMenu";
import { placeAutomationClip, targetLabel, targetParts } from "./automation";
import { ChannelRack } from "./components/ChannelRack";
import { DeviceRack } from "./components/DeviceRack";
import { MixerView } from "./components/MixerView";
import { DepecheEqualizerWindow } from "./components/DepecheEqualizerWindow";
import { PianoRoll } from "./components/PianoRoll";
import { PlaylistView } from "./components/PlaylistView";
import { RightBrowser } from "./components/RightBrowser";
import { TopMenuBar } from "./components/TopMenuBar";
import { DockWorkspace } from "./components/DockWorkspace";
import { SourceControlView } from "./components/SourceControlView";
import { MetersView } from "./components/MetersView";
import { vcsApi, type OpenedProject } from "./vcs/vcsApi";
import { vcsActions, useVcs } from "./vcs/vcsStore";
import { VersionNotice } from "./components/AboutDialog";
import { DialogHost } from "./dialogs/DialogHost";
import { appDialogs } from "./dialogs/appDialogs";
import { dialogClosed, isDialogOpen, onDialogProblem, openDialog } from "./dialogs/dialogStore";
import { provideCommands } from "./actions/commandStore";
import { runShortcut } from "./actions/keybindings";
import { appCommands } from "./actions/appCommands";
import { searchDialogs } from "./actions/CommandSearch";
import { shortcutDialogs } from "./actions/ShortcutsDialog";
import { settingsDialogs } from "./settings/SettingsDialog";
import { getSetting, setSetting, useSetting } from "./settings/settings";
import { useAppearance } from "./settings/useAppearance";
import { editHistory } from "./history";
import { AgentsStatus, agentDialogs, connectAgents } from "./agents";
import { DiagnosticsStatus, diagnosticsDialogs, wasReloaded } from "./diagnostics";
import type { SongRange } from "./playlist/SongOverview";
import { ExportNotice, ExportStatus, exportDialogs } from "./exporting";
import { cancelExport, connectExports, showExport, useHasExported, useIsExporting } from "./exporting/exportJob";
import { EditHistoryView } from "./history/EditHistoryView";
import { useAutosave } from "./recovery/useAutosave";
import { recoveryDialogs } from "./recovery";
import { accountDialogs } from "./account";
import { GuideOverlay, firstVisit, guideDialogs } from "./guides";
import { sampleDialogs } from "./samples";
import { GitBranch, Settings } from "lucide-react";
import { DEPECHE_EQ_ID } from "./types";
import { EffectWindow, ParamWindow } from "./components/EffectWindow";
import { SidechainPicker } from "./components/InsertRouting";
import { takesSidechain } from "./routing";
import type {
  ArrangementClip,
  AutomationClip,
  AutomationTarget,
  Channel,
  BrowserNode,
  MixerInsert,
  PianoNote,
  PluginDescriptor,
  Project,
  SongMarker,
  TimeChange,
  Telemetry,
  VocalChain,
  WorkspaceView,
} from "./types";
import { PaneFocusContext, type PaneId } from "./paneFocus";
import { EditorTabStrip, useEditorTabs } from "./components/EditorTabs";
import { AudioOutputMenu, savedAudioOutput } from "./components/AudioOutputMenu";
import { MidiInputMenu } from "./components/MidiInputMenu";
import { RecordControls } from "./components/RecordControls";
import { useNoteRecorder, type NoteRecorder } from "./noteRecorder";
import { useRecorder, type Recorder } from "./recorder";
import { frozenBehind, isFrozen, useFreeze } from "./useFreeze";
import { midiDialogs, useMidiControls } from "./midi";
import { tempoDialogs } from "./tempo";
import { clampBpm, cleanChanges, patternSignature, songGrid, songTime, tempoChangeAt } from "./tempo/songTime";

const QWERTY_KEY_MAP: Record<string, number> = {
  KeyZ: 0,
  KeyS: 1,
  KeyX: 2,
  KeyD: 3,
  KeyC: 4,
  KeyV: 5,
  KeyG: 6,
  KeyB: 7,
  KeyH: 8,
  KeyN: 9,
  KeyJ: 10,
  KeyM: 11,
  KeyQ: 12,
  Digit2: 13,
  KeyW: 14,
  Digit3: 15,
  KeyE: 16,
  KeyR: 17,
  Digit5: 18,
  KeyT: 19,
  Digit6: 20,
  KeyY: 21,
  Digit7: 22,
  KeyU: 23,
  KeyI: 24,
};

const NO_CHANNELS: Channel[] = [];

const EMPTY_TELEMETRY: Telemetry = {
  playhead_step: 0,
  is_playing: false,
  song_mode: false,
  peak_left: 0,
  peak_right: 0,
  sample_rate: 44100,
  device_name: "",
  scope: [],
  channel_peaks: [],
  insert_peaks: [],
};

const LAST_FILE_KEY = "ghostnote.lastFile";

export const App: React.FC = () => {
  const [project, setProject] = useState<Project | null>(null);
  const [plugins, setPlugins] = useState<PluginDescriptor[]>([]);
  const [discoveredVst, setDiscoveredVst] = useState<PluginDescriptor[]>([]);
  const [sampleTrees, setSampleTrees] = useState<BrowserNode[]>([]);
  const [deviceName, setDeviceName] = useState("Audio");
  const [sampleRate, setSampleRate] = useState(44100);
  const [selectedChannelId, setSelectedChannelId] = useState<number>(5);
  const [isPlaying, setIsPlaying] = useState(false);
  const [hintText, setHintText] = useState("");

  const [view, setView] = useState<WorkspaceView>("studio");
  const [automationEditId, setAutomationEditId] = useState<number | null>(null);
  const [songMode, setSongMode] = useState(false);
  const [showEditor, setShowEditor] = useState(true);
  // The main pane's tabs: the playlist, and piano rolls (VS Code-style preview / pinned).
  // Opening one on purpose brings the editor window back if it was closed.
  const editors = useEditorTabs(project?.channels ?? NO_CHANNELS, setSelectedChannelId, () => setShowEditor(true));
  const rightPaneMode = editors.active === "playlist" ? "playlist" : "roll";
  const [showBrowser, setShowBrowser] = useState(true);
  const [showRack, setShowRack] = useState(true);
  const [layoutResetToken, setLayoutResetToken] = useState(0);
  const [showMixer, setShowMixer] = useState(true);
  const [showDeviceRack, setShowDeviceRack] = useState(false);
  const [showGit, setShowGit] = useState(false);
  const [showEdits, setShowEdits] = useState(false);
  const [showMeters, setShowMeters] = useState(false);
  const vcs = useVcs();
  const [editorExpanded, setEditorExpanded] = useState(false);
  const [openEq, setOpenEq] = useState<{ bus: number; slot: number } | null>(null);
  // Built-in effects open in their own floating windows. `pluginId` is what the slot held when
  // the window opened: if the slot changes or empties, the window closes.
  const [fxWindows, setFxWindows] = useState<{ bus: number; slot: number; pluginId: string }[]>([]);
  const fxWindowSeen = useRef(new Set<string>());
  // One effect window at a time: opening another replaces it (the equalizer's window counts too).
  // A plugin with no editor of its own gets a window of its parameters instead (one channel).
  const [paramWindowChannel, setParamWindowChannel] = useState<number | null>(null);
  const openFxWindow = (bus: number, slot: number, pluginId: string) => {
    setOpenEq(null);
    setParamWindowChannel(null);
    setFxWindows([{ bus, slot, pluginId }]);
  };
  const closeFxWindow = (bus: number, slot: number) =>
    setFxWindows((cur) => cur.filter((w) => !(w.bus === bus && w.slot === slot)));
  const effectInSlot = (bus: number, slot: number) =>
    (bus === 0 ? project?.master_effects : project?.mixer[bus - 1]?.effects)?.[slot] ?? null;
  // A window closes when its effect is removed or swapped. A slot still empty is not that: the
  // effect may be on its way in (the window opens as the plugin is picked).
  useEffect(() => {
    if (!project || fxWindows.length === 0) return;
    const gone = fxWindows.filter((w) => {
      const key = `${w.bus}:${w.slot}:${w.pluginId}`;
      const fx = effectInSlot(w.bus, w.slot);
      if (fx?.plugin_id === w.pluginId) {
        fxWindowSeen.current.add(key);
        return false;
      }
      return fx !== null || fxWindowSeen.current.has(key);
    });
    if (gone.length === 0) return;
    gone.forEach((w) => fxWindowSeen.current.delete(`${w.bus}:${w.slot}:${w.pluginId}`));
    setFxWindows((cur) => cur.filter((w) => !gone.includes(w)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [project, fxWindows]);
  const qwertyEnabled = useSetting("input.qwerty");
  const showStatusBar = useSetting("layout.statusBar");
  const exporting = useIsExporting();
  const hasExported = useHasExported();
  useAppearance();
  const [focusedPane, setFocusedPane] = useState<PaneId | null>("rack");
  const paneFocus = useMemo(() => ({ focused: focusedPane, setFocused: setFocusedPane }), [focusedPane]);
  const [qwertyOctave, setQwertyOctave] = useState(() => getSetting("input.octave"));

  const telemetryRef = useRef<Telemetry>(EMPTY_TELEMETRY);
  /** The recorder, for callbacks made before it (set below on every render). */
  const recorderRef = useRef<Recorder | null>(null);
  // Held computer-keyboard notes: midi note -> the channel it started on.
  const noteRecorderRef = useRef<NoteRecorder | null>(null);
  const heldNotesRef = useRef<Map<number, number>>(new Map());

  useEffect(() => {
    let mounted = true;
    void dawBridge.getInitialState().then((init) => {
      if (!mounted) return;
      setProject(init.project);
      setPlugins(init.plugins);
      setDiscoveredVst(init.discovered_vst);
      setSampleTrees(init.sample_trees);
      setDeviceName(init.device_name);
      setSampleRate(init.sample_rate);
      // Reopen the output picked last time; if it's gone, the system default stays.
      const saved = savedAudioOutput();
      if (saved && isTauri) {
        void dawBridge
          .setAudioOutput(saved)
          .catch(() => setHintText(`"${saved}" isn't connected · playing through the system default`));
      }
      const bass = init.project.channels.find((c) => c.name.toLowerCase().includes("bass"));
      setSelectedChannelId(bass?.id ?? init.project.channels[0]?.id ?? 1);
      if (!isTauri) setHintText("Browser Preview");
    });

    const unsub = dawBridge.subscribeTelemetry((t) => {
      telemetryRef.current = t;
      recorderRef.current?.onTelemetry(t);
      setIsPlaying((prev) => (prev !== t.is_playing ? t.is_playing : prev));
      // The output can change under us (Windows default switched, device unplugged).
      if (t.device_name) {
        setDeviceName((prev) => {
          if (prev !== t.device_name && prev !== "Audio") setHintText(`Audio output: ${t.device_name}`);
          return t.device_name;
        });
      }
      setSampleRate((prev) => (prev !== t.sample_rate ? t.sample_rate : prev));
    });

    return () => {
      mounted = false;
      unsub();
    };
  }, []);

  /** While recording, the transport's buttons and keys end the take. */
  const endRecording = useCallback(() => {
    if (!recorderRef.current?.busy) return false;
    recorderRef.current.stop();
    return true;
  }, []);

  const handleTogglePlay = useCallback(() => {
    if (endRecording()) return;
    const next = !telemetryRef.current.is_playing;
    setIsPlaying(next);
    void dawBridge.setPlaying(next);
  }, [endRecording]);

  const handleStop = useCallback(() => {
    if (endRecording()) return;
    setIsPlaying(false);
    void dawBridge.stopPlayback();
  }, [endRecording]);

  /** Song mode plays the arrangement; pattern mode loops the current pattern. */
  const handleSetSongMode = useCallback((song: boolean) => {
    if (recorderRef.current?.busy && recorderRef.current.phase !== "starting") return;
    setSongMode(song);
    void dawBridge.setSongMode(song);
  }, []);

  /** Play/pause the active pattern directly from the Piano Roll (exits song mode if needed). */
  const handleTogglePlayPattern = useCallback(() => {
    if (endRecording()) return;
    if (telemetryRef.current.is_playing && !songMode) {
      setIsPlaying(false);
      void dawBridge.setPlaying(false);
    } else {
      if (songMode) {
        setSongMode(false);
        void dawBridge.setSongMode(false);
      }
      setIsPlaying(true);
      void dawBridge.setPlaying(true);
    }
  }, [songMode]);

  /** Play/pause the arrangement directly from Playlist (enters song mode if needed). */
  const handleTogglePlaySong = useCallback(() => {
    if (endRecording()) return;
    if (telemetryRef.current.is_playing && songMode) {
      setIsPlaying(false);
      void dawBridge.setPlaying(false);
    } else {
      if (!songMode) {
        setSongMode(true);
        void dawBridge.setSongMode(true);
      }
      setIsPlaying(true);
      void dawBridge.setPlaying(true);
    }
  }, [songMode]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (isDialogOpen()) return;
      const target = e.target as HTMLElement | null;
      const typing = !!target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA");
      if (runShortcut(e, typing) || typing) return;

      // Ctrl+A belongs to the focused panel; never select the whole page's text.
      if ((e.ctrlKey || e.metaKey) && e.code === "KeyA") {
        e.preventDefault();
        return;
      }
      if (e.code === "Escape" && editorExpanded) {
        e.preventDefault();
        setEditorExpanded(false);
        return;
      }

      if (e.ctrlKey || e.metaKey || e.altKey) return;
      const keyChannelId =
        focusedPane === "roll" && view === "studio" && typeof editors.active === "number"
          ? editors.active
          : selectedChannelId;
      noteKey(e.code, true, e.repeat, keyChannelId);
    };

    const onKeyUp = (e: KeyboardEvent) => noteKey(e.code, false, false, selectedChannelId);

    /** Computer-keyboard notes and octave keys, from this window or a plugin window. */
    const noteKey = (code: string, down: boolean, repeat: boolean, channelId: number) => {
      if (repeat || (down && !qwertyEnabled)) return;
      if (down && code === "BracketLeft") {
        setQwertyOctave((o) => Math.max(1, o - 1));
        return;
      }
      if (down && code === "BracketRight") {
        setQwertyOctave((o) => Math.min(6, o + 1));
        return;
      }
      const offset = QWERTY_KEY_MAP[code];
      if (offset === undefined) return;
      const midi = Math.max(12, Math.min(108, (qwertyOctave + 1) * 12 + offset));
      const held = heldNotesRef.current;
      if (down) {
        if (!held.has(midi)) {
          held.set(midi, channelId);
          noteRecorderRef.current?.noteOn(channelId, midi, 0.88, dawBridge.previewNoteOn(channelId, midi, 0.88));
        }
      } else {
        // Release on the channel the note started on, even if focus moved since.
        const startedOn = held.get(midi);
        if (startedOn !== undefined) {
          held.delete(midi);
          void dawBridge.previewNoteOff(startedOn, midi);
          noteRecorderRef.current?.noteOff(midi);
        }
      }
    };

    // Keys typed while a plugin window has focus arrive here, for that plugin's channel.
    const stopPluginKeys = dawBridge.onPluginKey(({ channel_id, code, down, repeat }) => {
      if (code === "Space") {
        if (down && !repeat) handleTogglePlay();
        return;
      }
      noteKey(code, down, repeat, channel_id);
    });

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      stopPluginKeys();
    };
  }, [
    handleTogglePlay,
    handleSetSongMode,
    songMode,
    editors.active,
    editors.openRoll,
    editors.showPlaylist,
    qwertyEnabled,
    qwertyOctave,
    selectedChannelId,
    focusedPane,
    view,
    editorExpanded,
  ]);

  /* ---- project files and version history (desktop app) ---- */

  const openPluginCatalog = () => void openDialog("plugin-catalog");
  const handlePluginsInstalled = async () => {
    const res = await dawBridge.rescanPlugins();
    setPlugins(res.plugins);
    setDiscoveredVst(res.discovered_vst);
    await vcsApi.resyncPlugins();
    setHintText("Plugins installed");
  };

  /** The part of the song that repeats. It belongs to the song that is open. */
  const [songLoop, setSongLoop] = useState<SongRange | null>(null);
  const forgetLoop = useCallback(() => {
    setSongLoop(null);
    void dawBridge.setSongLoop(null);
  }, []);
  // After a reload of the page the engine may still have one.
  useEffect(forgetLoop, [forgetLoop]);

  const applyOpened = (opened: OpenedProject, verb: string) => {
    if (verb !== "Saved to") forgetLoop();
    editHistory.restart(verb === "Saved to" ? "Saved as a new file" : "Opened");
    setProject(opened.project);
    setSelectedChannelId(opened.project.channels[0]?.id ?? 1);
    vcsActions.adopt(opened);
    const warn = opened.warnings[0];
    setHintText(warn ? `${verb}: ${warn}` : `${verb} ${opened.file}`);
    // Offers to download plugins the project names that this computer lacks.
    void vcsApi.pluginNeeds().then((needs) => {
      if (needs.some((n) => n.status !== "installed")) void openDialog("project-plugins");
    }, reportError);
  };
  const reportError = (e: unknown) => setHintText(typeof e === "string" ? e : e instanceof Error ? e.message : String(e));

  const handleNewProjectFile = () =>
    void vcsApi.newProject().then((o) => o && applyOpened(o, "Created"), reportError);
  const handleOpenProjectFile = () =>
    void vcsApi.openProject().then((o) => o && applyOpened(o, "Opened"), reportError);
  const handleImportProjectFolder = () =>
    void vcsApi.importFolder().then((o) => o && applyOpened(o, "Imported to"), reportError);
  const handleSaveProjectFileAs = () =>
    void vcsApi.saveAs().then((o) => o && applyOpened(o, "Saved to"), reportError);
  const handleSaveProjectFile = async () => {
    if (!isTauri) {
      setHintText("Saving projects needs the desktop app");
      return;
    }
    try {
      const file = await vcsApi.save();
      if (file === null) handleSaveProjectFileAs();
      else {
        setHintText(`Saved to ${file}`);
        void vcsActions.refresh(false);
      }
    } catch (e) {
      reportError(e);
    }
  };
  // Versions live inside the file, so a project that has none yet is saved first.
  const ensureProjectFile = async () => {
    if (vcs.file) return vcs.file;
    const saved = await vcsApi.saveAs();
    if (saved) applyOpened(saved, "Saved to");
    return saved?.file ?? null;
  };
  const lastCopy = useAutosave(async () => {
    if (vcs.file && !recorderRef.current?.busy) await vcsApi.save();
  }, reportError);

  // Undo and redo. Watching the project here covers every edit, wherever it was made.
  useEffect(() => {
    if (project) editHistory.observe(project);
  }, [project]);
  const showProject = (proj: Project) => {
    setProject(proj);
    setSelectedChannelId((id) => (proj.channels.some((c) => c.id === id) ? id : (proj.channels[0]?.id ?? 1)));
  };
  const stepHistory = (way: "undo" | "redo") => {
    const { entries, index } = editHistory.snapshot();
    void editHistory[way]().then((proj) => {
      if (!proj) return setHintText(`Nothing to ${way}`);
      showProject(proj);
      const now = editHistory.snapshot();
      const step = way === "undo" ? now.entries[now.index + 1] : (now.entries[now.index] ?? entries[index]);
      setHintText(`${way === "undo" ? "Undid" : "Redid"}: ${step?.label ?? "last change"}`);
    }, reportError);
  };

  const undoAgent = () =>
    void editHistory.undoAgent().then((proj) => {
      if (!proj) return;
      showProject(proj);
      setHintText("Undid what the agent changed");
    }, reportError);
  const onAgentProjectRef = useRef<(proj: Project, label: string) => void>(() => {});
  onAgentProjectRef.current = (proj, label) => {
    editHistory.recordAgent(proj, label);
    showProject(proj);
    setHintText(label);
  };
  useEffect(() => connectAgents((proj, label) => onAgentProjectRef.current(proj, label)), []);

  useEffect(() => onDialogProblem(setHintText), []);

  // Double-clicking a .gnote file starts Ghostnote with that project (or, if it is already running,
  // asks it to open it).
  const openHandlersRef = useRef({ applyOpened, reportError });
  openHandlersRef.current = { applyOpened, reportError };
  useEffect(() => {
    if (!isTauri) return;
    const openPending = () =>
      void vcsApi.pendingOpen().then((path) => {
        if (!path) return;
        const { applyOpened: apply, reportError: report } = openHandlersRef.current;
        vcsApi.openPath(path).then((o) => apply(o, "Opened"), report);
      });
    openPending();
    let off: (() => void) | undefined;
    let dead = false;
    void vcsApi.onOpenRequest(openPending).then((u) => {
      if (dead) u();
      else off = u;
    });
    return () => {
      dead = true;
      off?.();
    };
  }, []);

  // After Source Control loaded another version (discard, switch branch, restore), show it.
  useEffect(() => {
    vcsActions.setReloadHandler((proj) => {
      editHistory.restart("Loaded another version");
      setProject(proj);
      setSelectedChannelId((id) => (proj.channels.some((c) => c.id === id) ? id : (proj.channels[0]?.id ?? 1)));
      setHintText("Loaded that version of the project");
    });
    return () => vcsActions.setReloadHandler(null);
  }, []);

  const moveControlsRef = useRef<(values: { target: AutomationTarget; value: number }[]) => void>(() => {});
  const midiControls = useMidiControls({
    project,
    plugins,
    setProject,
    setHint: setHintText,
    move: (values) => moveControlsRef.current(values),
  });

  const freezing = useFreeze({ project, setProject, setHint: setHintText, select: setSelectedChannelId });

  const recorder = useRecorder({
    project,
    setProject,
    telemetryRef,
    songMode,
    setSongMode: handleSetSongMode,
    showPlaylist: () => {
      setView("studio");
      editors.showPlaylist();
      setFocusedPane("playlist");
    },
    // The mixer follows the selected channel, so the take's effects are at hand.
    onTake: setSelectedChannelId,
    onSetHint: setHintText,
  });

  // No sound into a microphone that is recording.
  const recordingRef = useRef(false);
  recordingRef.current = recorder.busy;
  useEffect(() => connectExports(setHintText, () => recordingRef.current), []);
  const recordedNotesRef = useRef<(list: { channelId: number; note: PianoNote }[]) => void>(() => {});
  const noteRecorder = useNoteRecorder({
    project,
    songMode,
    isPlaying,
    recording: recorder.busy,
    play: () => {
      setIsPlaying(true);
      void dawBridge.setPlaying(true);
    },
    setSongMode: handleSetSongMode,
    onNotes: (list) => recordedNotesRef.current(list),
    onSetHint: setHintText,
  });
  noteRecorderRef.current = noteRecorder;
  recorderRef.current = recorder;

  // The project file to come back to at the next start.
  useEffect(() => {
    if (vcs.file) localStorage.setItem(LAST_FILE_KEY, vcs.file);
  }, [vcs.file]);
  const reopenLast = async () => {
    // Only at a real start: a reloaded page finds the app with its project still open.
    if (!isTauri || sessionStorage.getItem(LAST_FILE_KEY)) return;
    sessionStorage.setItem(LAST_FILE_KEY, "1");
    const file = localStorage.getItem(LAST_FILE_KEY);
    if (!file || vcsFileRef.current || !getSetting("startup.reopen")) return;
    try {
      applyOpened(await vcsApi.openPath(file), "Opened");
    } catch {
      localStorage.removeItem(LAST_FILE_KEY);
      setHintText(`The last project is gone: ${file}`);
    }
  };
  const vcsFileRef = useRef(vcs.file);
  vcsFileRef.current = vcs.file;

  // Once, when the first project is there: unsaved work from last time, otherwise the welcome window.
  const greeted = useRef(false);
  const ready = project !== null;
  useEffect(() => {
    if (!ready || greeted.current) return;
    greeted.current = true;
    // The project is still open in the app; nothing may take its place.
    if (wasReloaded()) return;
    void (async () => {
      // First, because it decides whether what is opened next loads its VSTs.
      if (isTauri && (await openDialog("after-crash"))) await dialogClosed("after-crash");
      if (isTauri && (await openDialog("recovery", { args: { onlyIfAny: true } }))) return;
      await reopenLast();
      // Only the first time Ghostnote is opened; later it is in Settings > Guides.
      if (firstVisit()) await openDialog("welcome");
    })();
  }, [ready]);

  if (!project) {
    return (
      <div className="loading-screen">
        <img src={`${import.meta.env.BASE_URL}logo.png`} alt="" />
        <span>GHOSTNOTE</span>
      </div>
    );
  }

  const activePattern = project.patterns[project.active_pattern] ?? project.patterns[0];
  const selectedChannel =
    project.channels.find((c) => c.id === selectedChannelId) ?? project.channels[0];
  const selectedPlugin =
    plugins.find((p) => p.id === selectedChannel?.plugin_id) ??
    discoveredVst.find((p) => p.id === selectedChannel?.plugin_id);
  // The sampler and effects stay out of "add instrument" lists; effects go in the Mixer FX rack.
  const addablePlugins = plugins.filter((p) => p.loadable && p.category.toLowerCase() !== "effect");
  const effectPlugins = plugins.filter((p) => p.category.toLowerCase() === "effect");

  const handleTempoChange = (bpm: number, changes: TimeChange[]) => {
    if (recorder.busy) return setHintText("The tempo can't change while recording");
    const tempo = { bpm: clampBpm(bpm), time_changes: cleanChanges(changes) };
    setProject((p) => (p ? { ...p, ...tempo } : p));
    dawBridge
      .setTempo(tempo.bpm, tempo.time_changes)
      .then((changed) => {
        if (!changed) return;
        // The tempo may have moved on meanwhile.
        setProject((p) => (p ? { ...changed, bpm: p.bpm, time_changes: p.time_changes } : p));
        setHintText("Instruments frozen at the old tempos play themselves again. Freeze them once the tempo is right");
      })
      .catch((err) => setHintText(String(err)));
  };

  /** Sets the tempo that is heard at a place in the song. */
  const handleBpmChange = (bpm: number, at: number) => {
    const changes = project.time_changes ?? [];
    const change = tempoChangeAt(project, at);
    if (change) handleTempoChange(project.bpm, changes.map((c) => (c === change ? { ...c, bpm } : c)));
    else handleTempoChange(bpm, changes);
  };

  /** Adds a change at `bar`, at the playhead or after the last one, and opens the window to set it. */
  const handleAddTimeChange = (bar?: number) => {
    const changes = project.time_changes ?? [];
    const grid = songGrid(project);
    const taken = (at: number) => at <= 0 || changes.some((c) => c.bar === at);
    const playhead = songMode ? grid.floor(telemetryRef.current.playhead_step / 16) : 0;
    let at = bar ?? playhead;
    if (bar === undefined && taken(at)) at = grid.floor(Math.max(0, ...changes.map((c) => c.bar)) + 8);
    if (!taken(at)) {
      const id = Math.max(0, ...changes.map((c) => c.id)) + 1;
      handleTempoChange(project.bpm, [...changes, { id, bar: at, bpm: songTime(project).bpmAt(at) }]);
    }
    void openDialog("tempo", { field: "changes" });
  };

  const handleRenameProject = (name: string) => {
    const clean = name.trim().slice(0, 80);
    if (!clean) return;
    setProject((p) => (p ? { ...p, name: clean } : p));
    void dawBridge.setProjectName(clean);
  };

  const handleSwingChange = (swing: number) => {
    setProject((p) => (p ? { ...p, swing } : p));
    void dawBridge.setSwing(swing);
  };

  const handleMasterVolumeChange = (vol: number) => {
    setProject((p) => (p ? { ...p, master_volume: vol } : p));
    void dawBridge.setMasterVolume(vol);
  };

  const handleMetronomeToggle = () => {
    const next = !project.metronome;
    setProject((p) => (p ? { ...p, metronome: next } : p));
    void dawBridge.setMetronome(next);
  };

  const handleSelectPattern = (idx: number) => {
    void dawBridge.selectPattern(idx).then(setProject);
  };

  const handleRenamePattern = (idx: number, name: string) => {
    void dawBridge.renamePattern(idx, name).then(setProject).catch((err) => setHintText(String(err)));
  };

  const handleDeletePattern = (idx: number) => {
    void dawBridge.deletePattern(idx).then(setProject).catch((err) => setHintText(String(err)));
  };

  const handleClonePattern = () => {
    void dawBridge.cloneActivePattern().then(setProject).catch((err) => setHintText(String(err)));
  };

  const handleClearPattern = () => {
    void dawBridge.clearActivePattern().then(setProject);
  };

  const handleSetPatternSteps = (numSteps: number) => {
    void dawBridge.setPatternSteps(numSteps).then(setProject);
  };

  const handleOpenPluginEditor = (channelId: number) => {
    void dawBridge.openPluginEditor(channelId).catch((err) => {
      if (/no editor/i.test(String(err))) {
        // Some plugins (Kars, for one) have no window of their own: show their parameters.
        const ch = project?.channels.find((c) => c.id === channelId);
        const desc = ch && [...plugins, ...discoveredVst].find((p) => p.id === ch.plugin_id);
        if (!desc || desc.params.length === 0) {
          setHintText(`${ch?.name ?? "This plugin"} has no window and no parameters to show`);
          return;
        }
        setOpenEq(null);
        setFxWindows([]);
        setParamWindowChannel(channelId);
      } else {
        setHintText(String(err));
      }
    });
  };

  const handleAddChannel = (pluginId: string, customName?: string) => {
    const isVst = pluginId.startsWith("ext.");
    if (isVst) setHintText(`Loading ${customName ?? "plugin"}…`);
    void dawBridge
      .addChannel(pluginId, customName)
      .then((proj) => {
        setProject(proj);
        const added = proj.channels[proj.channels.length - 1];
        if (added) setSelectedChannelId(added.id);
        if (isVst) {
          if (added) setHintText(`Added ${added.name} on mixer track ${added.mixer_track ?? "–"}`);
          // The plugin's name and parameters are only known once it has loaded.
          return dawBridge.listPlugins().then((res) => {
            setPlugins(res.plugins);
            setDiscoveredVst(res.discovered_vst);
          });
        }
      })
      .catch((err) => setHintText(String(err)));
  };

  const handleAddSampleChannel = (path: string, name?: string) => {
    void dawBridge
      .addSampleChannel(path, name)
      .then((proj) => {
        setProject(proj);
        const added = proj.channels[proj.channels.length - 1];
        if (added) {
          setSelectedChannelId(added.id);
          setHintText(`Added sampler “${added.name}” on mixer track ${added.mixer_track ?? "–"}`);
        }
      })
      .catch((err) => setHintText(String(err)));
  };

  const handleReplaceChannelSample = (channelId: number, path: string, name?: string) => {
    const prevName = project?.channels.find((c) => c.id === channelId)?.name ?? "Channel";
    void dawBridge
      .replaceChannelSample(channelId, path, name)
      .then((proj) => {
        setProject(proj);
        const ch = proj.channels.find((c) => c.id === channelId);
        setSelectedChannelId(channelId);
        if (ch) {
          setHintText(`Replaced “${prevName}” with “${ch.name}” (pattern preserved)`);
          handleAuditionChannel(channelId);
        }
      })
      .catch((err) => setHintText(String(err)));
  };

  const handleReplaceChannelPlugin = (channelId: number, pluginId: string, name?: string) => {
    const prevName = project?.channels.find((c) => c.id === channelId)?.name ?? "Channel";
    void dawBridge
      .replaceChannelPlugin(channelId, pluginId, name)
      .then((proj) => {
        setProject(proj);
        const ch = proj.channels.find((c) => c.id === channelId);
        setSelectedChannelId(channelId);
        if (ch) {
          setHintText(`Replaced “${prevName}” with “${ch.name}” (pattern preserved)`);
          if (!ch.plugin_id.startsWith("ext.")) handleAuditionChannel(channelId);
        }
      })
      .catch((err) => setHintText(String(err)));
  };

  const handleRemoveChannel = (channelId: number) => {
    void dawBridge
      .removeChannel(channelId)
      .then((proj) => {
        setProject(proj);
        if (selectedChannelId === channelId) {
          setSelectedChannelId(proj.channels[0]?.id ?? 1);
        }
      })
      .catch((err) => setHintText(String(err)));
  };

  /** Removes several channels, one after another, then shows the final project once. */
  const handleRemoveChannels = (channelIds: number[]) => {
    void (async () => {
      let proj: Project | null = null;
      for (const id of channelIds) {
        try {
          proj = await dawBridge.removeChannel(id);
        } catch (err) {
          setHintText(String(err));
        }
      }
      if (!proj) return;
      setProject(proj);
      if (channelIds.includes(selectedChannelId)) setSelectedChannelId(proj.channels[0]?.id ?? 1);
      setHintText(`Removed ${channelIds.length} channel${channelIds.length === 1 ? "" : "s"}`);
    })();
  };

  const handleDuplicateChannels = async (channelIds: number[]): Promise<number[]> => {
    const before = new Set(project?.channels.map((c) => c.id));
    try {
      const proj = await dawBridge.duplicateChannels(channelIds);
      setProject(proj);
      return proj.channels.filter((c) => !before.has(c.id)).map((c) => c.id);
    } catch (err) {
      setHintText(String(err));
      return [];
    }
  };

  const handleSetChannelMix = (
    channelId: number,
    volume: number,
    pan: number,
    muted: boolean,
    solo: boolean
  ) => {
    setProject((p) =>
      p
        ? {
            ...p,
            channels: p.channels.map((c) =>
              c.id === channelId ? { ...c, volume, pan, muted, solo } : c
            ),
          }
        : p
    );
    void dawBridge.setChannelMix(channelId, volume, pan, muted, solo);
  };

  const handleSetChannelRoute = (channelId: number, mixerTrack: number | null) => {
    setProject((p) =>
      p
        ? {
            ...p,
            channels: p.channels.map((c) => (c.id === channelId ? { ...c, mixer_track: mixerTrack } : c)),
          }
        : p
    );
    const name = project?.channels.find((c) => c.id === channelId)?.name ?? "Channel";
    setHintText(mixerTrack == null ? `${name} → master (no mixer track)` : `${name} → mixer track ${mixerTrack}`);
    dawBridge.setChannelRoute(channelId, mixerTrack).catch((err) => setHintText(String(err)));
  };

  const handleSetInsertMix = (track: number, insert: MixerInsert) => {
    setProject((p) =>
      p
        ? {
            ...p,
            mixer: p.mixer.map((ins, i) => (i === track - 1 ? { ...ins, ...insert } : ins)),
          }
        : p
    );
    void dawBridge.setInsertMix(track, insert);
  };

  const handleSetSendLevel = (track: number, target: number, level: number) => {
    setProject((p) => {
      if (!p) return p;
      const turned = (ins: MixerInsert) => ({ ...ins, sends: ins.sends?.map((s) => (s.target === target ? { ...s, level } : s)) });
      return { ...p, mixer: p.mixer.map((ins, i) => (i === track - 1 ? turned(ins) : ins)) };
    });
    dawBridge.setInsertSendLevel(track, target, level).catch((err) => setHintText(String(err)));
  };

  const handleSetFxSlot = (bus: number, slot: number, pluginId: string | null, customName?: string) => {
    const busName = bus === 0 ? "Master" : `Insert ${bus}`;
    if (pluginId?.startsWith("ext.")) setHintText(`Loading ${customName ?? "VST effect"} on ${busName}…`);
    void dawBridge
      .setFxSlot(bus, slot, pluginId, customName)
      .then((proj) => {
        setProject(proj);
        if (!pluginId) {
          setHintText(`Removed effect from ${busName} slot ${slot + 1}`);
          setOpenEq((cur) => (cur && cur.bus === bus && cur.slot === slot ? null : cur));
        } else {
          const loaded = (bus === 0 ? proj.master_effects : proj.mixer[bus - 1]?.effects)?.[slot];
          setHintText(`Loaded ${loaded?.name ?? customName ?? "effect"} on ${busName} · slot ${slot + 1}`);
          if (pluginId === DEPECHE_EQ_ID) {
            setOpenEq({ bus, slot });
          } else {
            setOpenEq((cur) => (cur && cur.bus === bus && cur.slot === slot ? null : cur));
          }
          if (pluginId.startsWith("ext.")) {
            void dawBridge.openFxEditor(bus, slot).catch(() => {});
            void dawBridge.listPlugins().then((res) => {
              setPlugins(res.plugins);
              setDiscoveredVst(res.discovered_vst);
            });
          }
        }
      })
      .catch((err) => setHintText(String(err)));
  };

  const handleSetFxEnabled = (bus: number, slot: number, enabled: boolean) => {
    void dawBridge
      .setFxEnabled(bus, slot, enabled)
      .then(setProject)
      .catch((err) => setHintText(String(err)));
  };

  const handleApplyVocalChain = (bus: number, chain: VocalChain) => {
    void dawBridge
      .applyVocalChain(bus, chain.id)
      .then((proj) => {
        setProject(proj);
        setHintText(`${chain.name}: ${chain.effects.join(" → ")}`);
      })
      .catch((err) => setHintText(String(err)));
  };

  const handleSetFxParam = (bus: number, slot: number, paramId: number, value: number) => {
    setProject((p) => {
      if (!p) return p;
      const patchList = (list?: (import("./types").EffectSlot | null)[]) =>
        (list ?? []).map((fx, i) => {
          if (i !== slot || !fx) return fx;
          const exists = fx.param_values.some(([id]) => id === paramId);
          const nextParams: [number, number][] = exists
            ? fx.param_values.map(([id, v]) => (id === paramId ? [id, value] : [id, v]))
            : [...fx.param_values, [paramId, value]];
          return { ...fx, param_values: nextParams };
        });
      if (bus === 0) return { ...p, master_effects: patchList(p.master_effects) };
      return {
        ...p,
        mixer: p.mixer.map((ins, i) => (i === bus - 1 ? { ...ins, effects: patchList(ins.effects) } : ins)),
      };
    });
    void dawBridge.setFxParam(bus, slot, paramId, value);
  };

  const handleSetFxMix = (bus: number, slot: number, mix: number) => {
    setProject((p) => {
      if (!p) return p;
      const patchList = (list?: (import("./types").EffectSlot | null)[]) =>
        (list ?? []).map((fx, i) => (i === slot && fx ? { ...fx, mix } : fx));
      if (bus === 0) return { ...p, master_effects: patchList(p.master_effects) };
      return {
        ...p,
        mixer: p.mixer.map((ins, i) => (i === bus - 1 ? { ...ins, effects: patchList(ins.effects) } : ins)),
      };
    });
    void dawBridge.setFxMix(bus, slot, mix);
  };

  const handleMoveFxSlot = (bus: number, from: number, to: number) => {
    void dawBridge
      .moveFxSlot(bus, from, to)
      .then((proj) => {
        setProject(proj);
        setOpenEq((cur) => {
          if (!cur || cur.bus !== bus) return cur;
          if (cur.slot === from) return { bus, slot: to };
          if (cur.slot === to) return { bus, slot: from };
          return cur;
        });
      })
      .catch((err) => setHintText(String(err)));
  };

  const handleOpenDepecheEq = (bus: number, slot: number) => {
    setFxWindows([]);
    setParamWindowChannel(null);
    setOpenEq((cur) => (cur && cur.bus === bus && cur.slot === slot ? null : { bus, slot }));
  };

  const handleOpenFxEditor = (bus: number, slot: number) => {
    void dawBridge.openFxEditor(bus, slot).catch((err) => setHintText(String(err)));
  };

  const handleSetChannelParam = (channelId: number, paramId: number, value: number) => {
    setProject((p) =>
      p
        ? {
            ...p,
            channels: p.channels.map((c) => {
              if (c.id !== channelId) return c;
              const exists = c.param_values.some(([id]) => id === paramId);
              const nextParams: [number, number][] = exists
                ? c.param_values.map(([id, v]) => (id === paramId ? [id, value] : [id, v]))
                : [...c.param_values, [paramId, value]];
              return { ...c, param_values: nextParams };
            }),
          }
        : p
    );
    void dawBridge.setChannelParam(channelId, paramId, value);
  };

  const handleToggleStep = (channelId: number, stepIdx: number, active: boolean) => {
    setProject((p) => {
      if (!p) return p;
      const patterns = p.patterns.map((pat, pi) => {
        if (pi !== p.active_pattern) return pat;
        const hasTrack = pat.tracks.some((t) => t.channel_id === channelId);
        const tracks = hasTrack
          ? pat.tracks.map((t) => {
              if (t.channel_id !== channelId) return t;
              return {
                ...t,
                steps: t.steps.map((s, si) => (si === stepIdx ? { ...s, active } : s)),
              };
            })
          : [
              ...pat.tracks,
              {
                channel_id: channelId,
                steps: Array.from({ length: pat.num_steps }, (_, si) => ({
                  active: si === stepIdx ? active : false,
                  velocity: 0.85,
                  note: 60,
                })),
                notes: [],
              },
            ];
        return { ...pat, tracks };
      });
      return { ...p, patterns };
    });
    void dawBridge.toggleStep(channelId, stepIdx, active);
  };

  const handleDropSampleOnArrangement = (path: string, name: string, track: number, bar: number) => {
    void dawBridge
      .dropSampleToArrangement(path, name, track, bar)
      .then((proj) => {
        setProject(proj);
        // Audio lands on the playlist, so Play has to play the playlist.
        if (!songMode) handleSetSongMode(true);
        const clean = name.replace(/\.[^.]+$/, "").replace(/_/g, " ");
        setHintText(`Placed “${clean}” on track ${track + 1}, bar ${Number((bar + 1).toFixed(2))}`);
      })
      .catch((err) => setHintText(String(err)));
  };

  const handleDropPluginOnArrangement = (pluginId: string, name: string, track: number, bar: number) => {
    void dawBridge
      .dropPluginToArrangement(pluginId, name, track, bar)
      .then((proj) => {
        setProject(proj);
        setHintText(`Placed “${name}” on track ${track + 1}, bar ${bar + 1}`);
      })
      .catch((err) => setHintText(String(err)));
  };

  const handleArrangementChange = (arrangement: ArrangementClip[], mutedTracks: number[]) => {
    setProject((p) => (p ? { ...p, arrangement, muted_tracks: mutedTracks } : p));
    void dawBridge.setArrangement(arrangement, mutedTracks).catch((err) => setHintText(String(err)));
  };

  const handleAutomationChange = (automation: AutomationClip[]) => {
    setProject((p) => (p ? { ...p, automation } : p));
    void dawBridge.setAutomation(automation).catch((err) => setHintText(String(err)));
  };

  const handleMarkersChange = (list: SongMarker[]) => {
    const markers = [...list].sort((a, b) => a.bar - b.bar);
    setProject((p) => (p ? { ...p, markers } : p));
    void dawBridge.setMarkers(markers).catch((err) => setHintText(String(err)));
  };

  const showPlaylistWindow = () => {
    setView("studio");
    editors.showPlaylist();
    setFocusedPane("playlist");
  };

  /** Right-click "Create automation clip": a flat clip at the control's value, curve editor open. */
  const handleCreateAutomation = (target: AutomationTarget) => {
    if (!project) return;
    const clip = placeAutomationClip(project, plugins, target, telemetryRef.current.playhead_step / 16);
    if (!clip) {
      setHintText("No free space for an automation clip: make room on the playlist first");
      return;
    }
    handleAutomationChange([...(project.automation ?? []), clip]);
    setAutomationEditId(clip.id);
    showPlaylistWindow();
    setHintText(`Automating ${targetLabel(target, project, plugins)}: edit the curve below the playlist`);
  };

  const handleEditAutomation = (id: number) => {
    setAutomationEditId(id);
    showPlaylistWindow();
  };

  /** Ruler click: play the song from there (switching to song mode). */
  const handleSeek = (step: number) => {
    if (recorder.busy) return setHintText("Stop recording to move in the song");
    if (!songMode) handleSetSongMode(true);
    void dawBridge.setPosition(step);
  };

  /** Plays a part of the song, in bars, over and over; null goes back to all of it. A part that was
   *  only resized plays on, unless the playhead is now outside it. */
  const handleLoopSong = (range: SongRange | null, resized = false) => {
    if (recorder.busy) return setHintText("Stop recording to move in the song");
    setSongLoop(range);
    void dawBridge.setSongLoop(range && [range.from * 16, range.to * 16]);
    if (!range) return setHintText("The whole song plays again");
    if (resized) {
      const at = telemetryRef.current.playhead_step / 16;
      if (songMode && (at < range.from || at >= range.to)) void dawBridge.setPosition(range.from * 16);
      return;
    }
    if (!songMode) handleSetSongMode(true);
    void dawBridge.setPosition(range.from * 16);
    if (!telemetryRef.current.is_playing) {
      setIsPlaying(true);
      void dawBridge.setPlaying(true);
    }
  };

  /** Values from a MIDI controller. Several at once may belong to one channel or mixer track. */
  moveControlsRef.current = (values) => {
    if (!project) return;
    const channels = new Map(project.channels.map((c) => [c.id, c]));
    const mixer = [...project.mixer];
    for (const { target, value } of values) {
      switch (target.kind) {
        case "master_volume":
          handleMasterVolumeChange(value);
          break;
        case "channel_volume":
        case "channel_pan": {
          const now = channels.get(target.channel);
          if (!now) break;
          const ch = { ...now, [target.kind === "channel_volume" ? "volume" : "pan"]: value };
          channels.set(ch.id, ch);
          handleSetChannelMix(ch.id, ch.volume, ch.pan, ch.muted, ch.solo);
          break;
        }
        case "channel_param":
          if (channels.has(target.channel)) handleSetChannelParam(target.channel, target.param, value);
          break;
        case "insert_volume":
        case "insert_pan": {
          const at = target.insert - 1;
          if (!mixer[at]) break;
          mixer[at] = { ...mixer[at], [target.kind === "insert_volume" ? "volume" : "pan"]: value };
          handleSetInsertMix(target.insert, mixer[at]);
          break;
        }
        case "fx_param": {
          const effects = target.bus === 0 ? project.master_effects : mixer[target.bus - 1]?.effects;
          if (effects?.[target.slot]) handleSetFxParam(target.bus, target.slot, target.param, value);
          break;
        }
      }
    }
  };

  const stepMarker = (by: 1 | -1) => {
    const markers = project?.markers ?? [];
    if (markers.length === 0) return setHintText("No song markers yet. Add one with the flag above the playlist");
    const now = songMode ? telemetryRef.current.playhead_step / 16 : -1;
    // Going back shortly after a part began means the one before it.
    const to = by > 0 ? markers.find((m) => m.bar > now + 0.01) : markers.filter((m) => m.bar < now - 0.5).pop();
    if (!to) return setHintText(by > 0 ? "This is the last part of the song" : "This is the first part of the song");
    handleSeek(to.bar * 16);
    setHintText(`Song position: ${to.name}`);
  };

  /** Selecting a channel; a piano-roll preview tab follows the selection. */
  const selectChannel = (id: number) => {
    setSelectedChannelId(id);
    editors.followSelection(id);
  };

  const handleUpdateNotes = (channelId: number, notes: PianoNote[]) => {
    // Editing in a preview tab keeps it, as in VS Code.
    editors.pin(channelId);
    setProject((p) => {
      if (!p) return p;
      const patterns = p.patterns.map((pat, pi) => {
        if (pi !== p.active_pattern) return pat;
        const hasTrack = pat.tracks.some((t) => t.channel_id === channelId);
        const tracks = hasTrack
          ? pat.tracks.map((t) => (t.channel_id === channelId ? { ...t, notes } : t))
          : [
              ...pat.tracks,
              {
                channel_id: channelId,
                steps: Array.from({ length: pat.num_steps }, () => ({
                  active: false,
                  velocity: 0.85,
                  note: 60,
                })),
                notes,
              },
            ];
        return { ...pat, tracks };
      });
      return { ...p, patterns };
    });
    void dawBridge.updateChannelNotes(channelId, notes);
  };

  const handleAuditionChannel = (channelId: number) => {
    const ch = project?.channels.find((c) => c.id === channelId);
    if (project && ch && isFrozen(project.channels, ch)) {
      setHintText(`${ch.name} is frozen: unfreeze it to play it`);
      return;
    }
    void dawBridge.previewNoteOn(channelId, 60, 0.85);
    window.setTimeout(() => void dawBridge.previewNoteOff(channelId, 60), 220);
  };

  const handlePluginFoldersScanned = (res: import("./types").RescanResult) => {
    setPlugins(res.plugins);
    setDiscoveredVst(res.discovered_vst);
    setHintText(res.message);
  };

  const handleRescanPlugins = () => {
    void dawBridge.rescanPlugins().then((res) => {
      setPlugins(res.plugins);
      setDiscoveredVst(res.discovered_vst);
      setHintText(res.message);
    });
  };

  const handleAddSampleFolder = () => {
    void dawBridge.addSampleFolderDialog().then((trees) => {
      if (trees.length > 0) setSampleTrees(trees);
    });
  };

  const rackPatternProps = {
    pattern: activePattern,
    patternIndex: project.active_pattern,
    patternCount: project.patterns.length,
    signature: patternSignature(project, project.active_pattern),
    swing: project.swing,
    onSelectPattern: handleSelectPattern,
    onClonePattern: handleClonePattern,
    onSwingChange: handleSwingChange,
  };

  const handleRecordedNotes = (list: { channelId: number; note: PianoNote }[]) => {
    const tracks = project?.patterns[project.active_pattern]?.tracks ?? [];
    for (const id of new Set(list.map((n) => n.channelId))) {
      if (!project?.channels.some((c) => c.id === id)) continue;
      const fresh = list.filter((n) => n.channelId === id).map((n) => n.note);
      const same = (a: PianoNote, b: PianoNote) => a.pitch === b.pitch && Math.abs(a.start_step - b.start_step) < 1e-3;
      const old = tracks.find((t) => t.channel_id === id)?.notes ?? [];
      handleUpdateNotes(id, [...old.filter((o) => !fresh.some((n) => same(n, o))), ...fresh]);
    }
  };
  recordedNotesRef.current = handleRecordedNotes;

  const statusHint = hintText || (qwertyEnabled ? "Type Z–M / Q–I to play notes · [ ] change octave" : "");

  const browserNode = (
    <RightBrowser
      project={project}
      plugins={addablePlugins}
      discoveredVst={discoveredVst}
      sampleTrees={sampleTrees}
      selectedChannelId={selectedChannelId}
      dockSide="left"
      onAddChannel={handleAddChannel}
      onAddSampleChannel={handleAddSampleChannel}
      onSelectChannel={selectChannel}
      onSelectPattern={handleSelectPattern}
      onRescanPlugins={handleRescanPlugins}
      onAddSampleFolder={handleAddSampleFolder}
      onGetPlugins={isTauri ? openPluginCatalog : undefined}
      onSetHint={setHintText}
    />
  );

  const rackElement = (
    <ChannelRack
      channels={project.channels}
      mixer={project.mixer}
      {...rackPatternProps}
      plugins={addablePlugins}
      vstPlugins={discoveredVst}
      onGetPlugins={isTauri ? openPluginCatalog : undefined}
      selectedChannelId={selectedChannelId}
      telemetryRef={telemetryRef}
      onSelectChannel={selectChannel}
      onOpenPianoRoll={(id) => {
        editors.openRoll(id, true);
        setFocusedPane("roll");
      }}
      onPreviewPianoRoll={(id) => {
        editors.openRoll(id);
        setFocusedPane("roll");
      }}
      onToggleStep={handleToggleStep}
      onSetChannelMix={handleSetChannelMix}
      onSetChannelRoute={handleSetChannelRoute}
      onAddSampleChannel={handleAddSampleChannel}
      onAddChannel={handleAddChannel}
      onReplaceChannelSample={handleReplaceChannelSample}
      onReplaceChannelPlugin={handleReplaceChannelPlugin}
      onOpenPluginEditor={handleOpenPluginEditor}
      onRemoveChannel={handleRemoveChannel}
      onRemoveChannels={handleRemoveChannels}
      onDuplicateChannels={handleDuplicateChannels}
              freezing={freezing}
      onFillSteps={(id, n) => void dawBridge.fillSteps(id, n).then(setProject)}
      onClearChannelSteps={(id) => void dawBridge.clearChannelSteps(id).then(setProject)}
      onSetPatternSteps={handleSetPatternSteps}
      onAuditionChannel={handleAuditionChannel}
      onSetHint={setHintText}
    />
  );

  const editorElement = (
    <div className="top-right-pane">
      <EditorTabStrip
        tabs={editors.tabs}
        active={editors.active}
        channels={project.channels}
        onActivate={(ed) => {
          editors.activate(ed);
          setFocusedPane(ed === "playlist" ? "playlist" : "roll");
        }}
        onPin={editors.pin}
        onMove={editors.move}
          onClose={editors.close}
      />
      {editors.active === "playlist" ? (
        <PlaylistView
          project={project}
          telemetryRef={telemetryRef}
          isPlayingSong={isPlaying && songMode}
          onTogglePlaySong={handleTogglePlaySong}
          isExpanded={editorExpanded}
          onToggleExpand={() => setEditorExpanded((v) => !v)}
          onSelectPattern={handleSelectPattern}
          onRenamePattern={handleRenamePattern}
          onDeletePattern={handleDeletePattern}
          onSetHint={setHintText}
          onArrangementChange={handleArrangementChange}
          onSeek={handleSeek}
          songLoop={songLoop}
          onLoopSong={handleLoopSong}
          onDropSample={handleDropSampleOnArrangement}
          onDropPlugin={handleDropPluginOnArrangement}
          automation={project.automation}
          plugins={plugins}
          onAutomationChange={handleAutomationChange}
          onMarkersChange={handleMarkersChange}
          onTimeChangesChange={(changes) => handleTempoChange(project.bpm, changes)}
          onAddTimeChange={handleAddTimeChange}
          editingAutomationId={automationEditId}
          onEditAutomation={setAutomationEditId}
          onCreateAutomation={handleCreateAutomation}
          recorder={recorder}
        />
      ) : (
        <PianoRoll
          key={editors.active}
          channel={project.channels.find((c) => c.id === editors.active)}
          pattern={activePattern}
          signature={patternSignature(project, project.active_pattern)}
          nextNoteId={project.next_note_id}
          recordingNotes={noteRecorder.on}
          minLoop={noteRecorder.minLoop}
          onToggleRecordNotes={noteRecorder.toggle}
          telemetryRef={telemetryRef}
          isPlayingPattern={isPlaying && !songMode}
          onTogglePlayPattern={handleTogglePlayPattern}
          isExpanded={editorExpanded}
          onToggleExpand={() => setEditorExpanded((v) => !v)}
          onUpdateNotes={handleUpdateNotes}
          onPreviewNoteOn={(id, pitch, vel) =>
            void dawBridge.previewNoteOn(id, pitch, vel)
          }
          onPreviewNoteOff={(id, pitch) => void dawBridge.previewNoteOff(id, pitch)}
          onSetHint={setHintText}
          heldNotesRef={heldNotesRef}
        />
      )}
    </div>
  );

  const mixerElement = (
    <MixerView
    channels={project.channels}
    mixer={project.mixer}
    masterEffects={project.master_effects ?? []}
    masterVolume={project.master_volume}
    selectedChannelId={selectedChannelId}
    effectPlugins={effectPlugins}
    vstPlugins={discoveredVst}
    telemetryRef={telemetryRef}
    onSelectChannel={selectChannel}
    onSetInsertMix={handleSetInsertMix}
    onSetChannelRoute={handleSetChannelRoute}
    onProject={setProject}
    onSetSendLevel={handleSetSendLevel}
    onMasterVolumeChange={handleMasterVolumeChange}
    onSetFxSlot={handleSetFxSlot}
    onApplyVocalChain={handleApplyVocalChain}
    onSetFxEnabled={handleSetFxEnabled}
    onSetFxParam={handleSetFxParam}
    onSetFxMix={handleSetFxMix}
    onMoveFxSlot={handleMoveFxSlot}
    onOpenFxEditor={handleOpenFxEditor}
    onOpenDepecheEq={handleOpenDepecheEq}
    fxWindows={fxWindows}
    onOpenFxWindow={openFxWindow}
    onCloseFxWindow={closeFxWindow}
    openEq={openEq}
    onSetHint={setHintText}
    />
  );

  const deviceElement = (
    <DeviceRack
    channel={selectedChannel}
    plugin={selectedPlugin}
    onSetParam={handleSetChannelParam}
    onOpenEditor={handleOpenPluginEditor}
    onSetHint={setHintText}
    />
  );

  const loadDemo = (id: DemoSongId) =>
    void dawBridge.loadDemoSong(id).then((proj) => {
      editHistory.restart();
      forgetLoop();
      setProject(proj);
      setSelectedChannelId(proj.channels[0]?.id ?? 1);
      setHintText(`Loaded demo: ${proj.name}`);
    });

  const handleNewUnsaved = () =>
    void dawBridge.newProject().then((proj) => {
      editHistory.restart("New project");
      forgetLoop();
      setProject(proj);
      void vcsActions.refresh(false);
    }, reportError);
  const handleLoadStarter = () =>
    void dawBridge.loadStarterProject().then((proj) => {
      editHistory.restart("Starter beat");
      forgetLoop();
      setProject(proj);
      void vcsActions.refresh(false);
    }, reportError);
  const handleToggleMixer = () => {
    if (editorExpanded) {
      setEditorExpanded(false);
      setShowMixer(true);
    } else {
      setShowMixer((v) => !v);
    }
  };
  const handleToggleEditor = () => {
    if (editorExpanded) setEditorExpanded(false);
    setShowEditor((v) => !v);
  };
  const handleSetEditorMode = (mode: "playlist" | "roll") => {
    setView("studio");
    if (mode === "playlist") {
      editors.showPlaylist();
      setFocusedPane("playlist");
    } else {
      editors.openRoll(selectedChannelId);
      setFocusedPane("roll");
    }
  };
  const handleImportMidi = () =>
    void dawBridge
      .importMidi()
      .then((res) => {
        if (!res) return;
        setProject(res.project);
        setHintText(
          `Imported ${res.channels} instrument${res.channels === 1 ? "" : "s"} as a new pattern after the song` +
            (res.warnings.length ? ` · ${res.warnings[0]}` : ""),
        );
      })
      .catch((err) => setHintText(String(err)));
  const handleExportMidi = (patternOnly: boolean) =>
    void dawBridge
      .exportMidi(patternOnly)
      .then((path) => path && setHintText(`Exported MIDI to ${path}`))
      .catch((err) => setHintText(String(err)));

  provideCommands(
    "app",
    appCommands({
      shown: { browser: showBrowser, rack: showRack, editor: showEditor, mixer: showMixer, device: showDeviceRack, git: showGit, edits: showEdits, meters: showMeters },
      toggle: {
        browser: () => setShowBrowser((v) => !v),
        rack: () => setShowRack((v) => !v),
        editor: handleToggleEditor,
        mixer: handleToggleMixer,
        device: () => setShowDeviceRack((v) => !v),
        git: () => setShowGit((v) => !v),
        edits: () => setShowEdits((v) => !v),
        meters: () => setShowMeters((v) => !v),
      },
      show: (id) => {
        setView("studio");
        setEditorExpanded(false);
        const set = { browser: setShowBrowser, rack: setShowRack, editor: setShowEditor, mixer: setShowMixer, device: setShowDeviceRack, git: setShowGit, edits: setShowEdits, meters: setShowMeters };
        set[id](true);
      },
      songMode,
      metronome: project.metronome,
      qwerty: qwertyEnabled,
      plugins: [...addablePlugins, ...discoveredVst.filter(isInstrumentPlugin)],
      undo: () => stepHistory("undo"),
      redo: () => stepHistory("redo"),
      play: handleTogglePlay,
      stop: handleStop,
      record: recorder.toggle,
      setSongMode: handleSetSongMode,
      toggleMetronome: handleMetronomeToggle,
      showEditor: handleSetEditorMode,
      switchEditor: () => handleSetEditorMode(editors.active === "playlist" ? "roll" : "playlist"),
      toggleRackView: () => {
        setEditorExpanded(false);
        setView((v) => (v === "rack" ? "studio" : "rack"));
      },
      resetLayout: () => setLayoutResetToken((n) => n + 1),
      newProject: handleNewUnsaved,
      loadStarter: handleLoadStarter,
      importMidi: handleImportMidi,
      exportMidi: handleExportMidi,
      clonePattern: handleClonePattern,
      clearPattern: handleClearPattern,
      addChannel: handleAddChannel,
      rescanPlugins: handleRescanPlugins,
      stepPattern: (by) => {
        const to = project.active_pattern + by;
        if (project.patterns[to]) handleSelectPattern(to);
      },
      patternSteps: project.patterns[project.active_pattern]?.num_steps ?? 16,
      setPatternSteps: handleSetPatternSteps,
      deletePattern: () => handleDeletePattern(project.active_pattern),
      channel: ((ch) =>
        ch && {
          muted: ch.muted,
          solo: ch.solo,
          toggleMute: () => handleSetChannelMix(ch.id, ch.volume, ch.pan, !ch.muted, ch.solo),
          toggleSolo: () => handleSetChannelMix(ch.id, ch.volume, ch.pan, ch.muted, !ch.solo),
          duplicate: () => void handleDuplicateChannels([ch.id]),
          remove: () => handleRemoveChannel(ch.id),
          openPlugin: () => handleOpenPluginEditor(ch.id),
          openRoll: () => handleSetEditorMode("roll"),
          frozen: isFrozen(project.channels, ch) || !!frozenBehind(project.channels, ch.id),
          freeze: () => void freezing.freeze(frozenBehind(project.channels, ch.id)?.id ?? ch.id),
          unfreeze: () => void freezing.unfreeze(ch.id),
        })(project.channels.find((c) => c.id === selectedChannelId)),
      cancelFreeze: freezing.busy != null ? freezing.cancel : undefined,
      clearSongLoop: songLoop ? () => handleLoopSong(null) : undefined,
      exporting,
      cancelExport,
      showExport: hasExported ? showExport : undefined,
      editorExpanded,
      toggleEditorExpanded: () => setEditorExpanded((v) => !v),
      addSampleFolder: handleAddSampleFolder,
      recordSettings: () => recorder.setPanelOpen(true),
      stepMarker,
      addTimeChange: () => {
        handleSetEditorMode("playlist");
        handleAddTimeChange();
      },
      recordingNotes: noteRecorder.on,
      recordNotes: noteRecorder.toggle,
      resetLoudness: () => void dawBridge.resetLoudness(),
      undoAgent,
      demos: isTauri ? [] : DEMO_SONGS.map((s) => ({ title: s.title, load: () => loadDemo(s.id) })),
      files: isTauri
        ? {
            create: handleNewProjectFile,
            open: handleOpenProjectFile,
            save: () => void handleSaveProjectFile(),
            saveAs: handleSaveProjectFileAs,
            importFolder: handleImportProjectFolder,
          }
        : undefined,
    }),
  );

  const dialogs = [
    ...exportDialogs(),
    ...appDialogs({
      project,
      sampleRate,
      setHint: setHintText,
      onPluginsInstalled: handlePluginsInstalled,
      onPluginFoldersScanned: handlePluginFoldersScanned,
      ensureProjectFile,
    }),
    ...searchDialogs,
    ...shortcutDialogs,
    ...settingsDialogs,
    ...guideDialogs,
    ...tempoDialogs({ project, onChange: handleTempoChange, onAdd: () => handleAddTimeChange() }),
    ...midiDialogs({ project, plugins, controls: midiControls }),
    ...sampleDialogs({
      project,
      selectedChannelId,
      onChannelParam: handleSetChannelParam,
      onProject: setProject,
      onSelectChannel: setSelectedChannelId,
      onAudition: handleAuditionChannel,
      setHint: setHintText,
    }),
    ...accountDialogs,
    ...agentDialogs(undoAgent),
    ...diagnosticsDialogs,
    ...recoveryDialogs(({ project: proj, file, warnings }) => {
      editHistory.restart("Recovered");
      forgetLoop();
      showProject(proj);
      void vcsActions.refresh(false);
      setHintText(warnings[0] ?? (file ? `Recovered unsaved changes. Save to put them into ${file}` : "Recovered. Save to give the project a file"));
    }),
  ];

  const dockPanels = {
    browser: browserNode,
    rack: rackElement,
    editor: editorElement,
    mixer: mixerElement,
    device: deviceElement,
    git: <SourceControlView onOpenProject={handleOpenProjectFile} onSaveAs={handleSaveProjectFileAs} />,
    edits: <EditHistoryView onProject={showProject} onProblem={reportError} />,
    meters: <MetersView telemetryRef={telemetryRef} />,
  };

  return (
    <PaneFocusContext.Provider value={paneFocus}>
    <AutomationMenuProvider
      clips={project.automation ?? []}
      parts={(t) => targetParts(t, project, plugins)}
      onCreate={handleCreateAutomation}
      onEdit={handleEditAutomation}
      midi={midiControls}
    >
    <div className="daw-root">
      <VersionNotice />
      <ExportNotice statusBar={showStatusBar} />
      <DialogHost dialogs={dialogs} />
      <GuideOverlay />
      <TopMenuBar
        project={project}
        plugins={addablePlugins}
        telemetryRef={telemetryRef}
        isPlaying={isPlaying}
        view={view}
        showBrowser={showBrowser}
        showMixer={showMixer}
        showDeviceRack={showDeviceRack}
        qwertyEnabled={qwertyEnabled}
        onSetHint={setHintText}
        onTogglePlay={handleTogglePlay}
        recordControls={
          <RecordControls
            recorder={recorder}
            project={project}
            telemetryRef={telemetryRef}
            onMetronomeToggle={handleMetronomeToggle}
            onProject={setProject}
            onSetHint={setHintText}
          />
        }
        onStop={handleStop}
        onBpmChange={handleBpmChange}
        onRenameProject={handleRenameProject}
        onMasterVolumeChange={handleMasterVolumeChange}
        onMetronomeToggle={handleMetronomeToggle}
        onClonePattern={handleClonePattern}
        onClearPattern={handleClearPattern}
        onAddChannel={handleAddChannel}
        onGetPlugins={isTauri ? openPluginCatalog : undefined}
        onNewProject={handleNewUnsaved}
        onLoadStarter={handleLoadStarter}
        onLoadDemo={
          isTauri
            ? undefined
            : loadDemo
        }
        onImportMidi={handleImportMidi}
        onExportMidi={handleExportMidi}
        onNewProjectFile={isTauri ? handleNewProjectFile : undefined}
        onOpenProjectFile={isTauri ? handleOpenProjectFile : undefined}
        onSaveProjectFile={isTauri ? () => void handleSaveProjectFile() : undefined}
        onSaveProjectFileAs={isTauri ? handleSaveProjectFileAs : undefined}
        onSaveVersion={isTauri ? () => void openDialog("save-version") : undefined}
        onShowVersions={isTauri ? () => setShowGit(true) : undefined}
        onImportProjectFolder={isTauri ? handleImportProjectFolder : undefined}
        onCheckProjectPlugins={isTauri ? () => void openDialog("project-plugins") : undefined}
        onRescanPlugins={handleRescanPlugins}
        onPluginFolders={() => void openDialog("plugin-folders")}
        onSetView={(next) => {
          setView(next);
        }}
        editorMode={view === "rack" ? null : view === "roll" ? "roll" : rightPaneMode}
        onSetEditorMode={handleSetEditorMode}
        onExport={(format) => void openDialog("export", { args: { format } })}
        songMode={songMode}
        onSetSongMode={handleSetSongMode}
        onToggleBrowser={() => setShowBrowser((v) => !v)}
        showRack={showRack}
        onToggleRack={() => setShowRack((v) => !v)}
        showEditor={showEditor}
        onToggleEditor={handleToggleEditor}
        onToggleMixer={handleToggleMixer}
        showGit={showGit}
        onToggleGit={() => setShowGit((v) => !v)}
        showMeters={showMeters}
        onToggleMeters={() => setShowMeters((v) => !v)}
        onToggleDeviceRack={() => setShowDeviceRack((v) => !v)}
        onResetLayout={() => setLayoutResetToken((n) => n + 1)}
        onToggleQwerty={() => setSetting("input.qwerty", !qwertyEnabled)}
      />

      <div className="daw-body">
        <div className="dock-host" style={{ display: view === "studio" ? "flex" : "none" }}>
          <DockWorkspace
            panels={dockPanels}
            visible={{ rack: showRack, editor: showEditor, browser: showBrowser, mixer: showMixer, device: showDeviceRack, git: showGit, edits: showEdits, meters: showMeters }}
            onVisibleChange={(id, v) => {
              if (id === "rack") setShowRack(v);
              else if (id === "editor") setShowEditor(v);
              else if (id === "browser") setShowBrowser(v);
              else if (id === "mixer") setShowMixer(v);
              else if (id === "git") setShowGit(v);
              else if (id === "edits") setShowEdits(v);
              else if (id === "meters") setShowMeters(v);
              else setShowDeviceRack(v);
            }}
            editorExpanded={editorExpanded}
            onEditorExpandedChange={setEditorExpanded}
            resetToken={layoutResetToken}
          />
        </div>
        {view !== "studio" && (
          <main className="daw-workspace">
            <div className="workspace-top-area" style={{ flex: "1 1 0%" }}>
          {view === "rack" && (
            <ChannelRack
              channels={project.channels}
              mixer={project.mixer}
              {...rackPatternProps}
              plugins={addablePlugins}
              vstPlugins={discoveredVst}
              onGetPlugins={isTauri ? openPluginCatalog : undefined}
              selectedChannelId={selectedChannelId}
              telemetryRef={telemetryRef}
              onSelectChannel={selectChannel}
              onOpenPianoRoll={(id) => {
                setSelectedChannelId(id);
                setView("roll");
              }}
              onPreviewPianoRoll={(id) => {
                setSelectedChannelId(id);
                setView("roll");
              }}
              onToggleStep={handleToggleStep}
              onSetChannelMix={handleSetChannelMix}
              onSetChannelRoute={handleSetChannelRoute}
              onAddSampleChannel={handleAddSampleChannel}
              onAddChannel={handleAddChannel}
              onReplaceChannelSample={handleReplaceChannelSample}
              onReplaceChannelPlugin={handleReplaceChannelPlugin}
              onOpenPluginEditor={handleOpenPluginEditor}
              onRemoveChannel={handleRemoveChannel}
              onRemoveChannels={handleRemoveChannels}
              onDuplicateChannels={handleDuplicateChannels}
              freezing={freezing}
              onFillSteps={(id, n) => void dawBridge.fillSteps(id, n).then(setProject)}
              onClearChannelSteps={(id) => void dawBridge.clearChannelSteps(id).then(setProject)}
              onSetPatternSteps={handleSetPatternSteps}
              onAuditionChannel={handleAuditionChannel}
              onSetHint={setHintText}
            />
          )}

          {view === "roll" && (
            <PianoRoll
              channel={selectedChannel}
              pattern={activePattern}
              signature={patternSignature(project, project.active_pattern)}
              nextNoteId={project.next_note_id}
              recordingNotes={noteRecorder.on}
              minLoop={noteRecorder.minLoop}
              onToggleRecordNotes={noteRecorder.toggle}
              telemetryRef={telemetryRef}
              isPlayingPattern={isPlaying && !songMode}
              onTogglePlayPattern={handleTogglePlayPattern}
              isExpanded={editorExpanded}
              onToggleExpand={() => setEditorExpanded((v) => !v)}
              onUpdateNotes={handleUpdateNotes}
              onPreviewNoteOn={(id, pitch, vel) => void dawBridge.previewNoteOn(id, pitch, vel)}
              onPreviewNoteOff={(id, pitch) => void dawBridge.previewNoteOff(id, pitch)}
              onSetHint={setHintText}
              heldNotesRef={heldNotesRef}
            />
          )}
            </div>
          </main>
        )}
      </div>

      {showStatusBar && (
      <footer className="statusbar">
        <div className="status-left">
          <button
            className="status-git"
            title="Source Control (Ctrl+Shift+G)"
            onClick={() => setShowGit((v) => !v)}
          >
            <GitBranch size={12} />
            <span>
              {vcs.mode === "real" && !vcs.file ? "Not saved" : vcs.viewing ? `${vcs.branch} @ ${vcs.viewing.slice(0, 7)}` : vcs.branch}
              {vcs.files.length > 0 ? ` · ${vcs.files.length}` : ""}
            </span>
          </button>
          <button className="status-gear" title="Settings" aria-label="Settings" onClick={() => void openDialog("settings")}>
            <Settings size={12} />
          </button>
          <span className="status-hint" key={statusHint}>
            {statusHint}
          </span>
        </div>
        <div className="status-right">
          {import.meta.env.VITE_DEMO && (
            <a
              className="status-demo"
              href="https://github.com/TimurCravtov/Ghostnote"
              target="_blank"
              rel="noreferrer"
              title="This is the browser demo with a simulated backend. Get the desktop app on GitHub."
            >
              DEMO
            </a>
          )}
          {noteRecorder.on && (
            <button className="status-item rec-notes-status" onClick={noteRecorder.toggle} title="Stop recording notes (Shift+N)">
              <span aria-hidden="true">●</span> {isPlaying ? "RECORDING NOTES" : "WAITING FOR A NOTE"}
            </button>
          )}
          {qwertyEnabled && <span className="status-item">OCT {qwertyOctave}</span>}
          {lastCopy !== null && (
            <button className="status-item status-copy" title="Unsaved changes are copied for recovery. Click for the settings." onClick={() => void openDialog("settings", { field: "autosave.enabled" })}>
              COPY {new Date(lastCopy).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}
            </button>
          )}
          <ExportStatus />
          <DiagnosticsStatus telemetryRef={telemetryRef} />
          <AgentsStatus />
          <span className="status-item">{project.channels.length} CH</span>
          <MidiInputMenu selectedChannelId={selectedChannelId} onSetHint={setHintText} />
          <AudioOutputMenu
            deviceName={deviceName}
            sampleRate={sampleRate}
            live={isPlaying}
            onSetHint={setHintText}
          />
        </div>
      </footer>
      )}
      {openEq && (() => {
        const list =
          openEq.bus === 0
            ? project.master_effects ?? []
            : project.mixer[openEq.bus - 1]?.effects ?? [];
        const eqFx = list[openEq.slot];
        if (!eqFx || eqFx.plugin_id !== DEPECHE_EQ_ID) return null;
        const fed =
          openEq.bus === 0
            ? []
            : project.channels.filter((c) => c.mixer_track === openEq.bus);
        const busLabel =
          openEq.bus === 0
            ? "Master"
            : fed.length === 0
              ? `Insert ${openEq.bus}`
              : fed.length === 1
                ? `${fed[0].name} (Ins ${openEq.bus})`
                : `${fed[0].name} +${fed.length - 1} (Ins ${openEq.bus})`;
        return (
          <DepecheEqualizerWindow
            bus={openEq.bus}
            slot={openEq.slot}
            busLabel={busLabel}
            fx={eqFx}
            telemetryRef={telemetryRef}
            onSetParam={handleSetFxParam}
            onSetEnabled={handleSetFxEnabled}
            onSetMix={handleSetFxMix}
            onClose={() => setOpenEq(null)}
            onSetHint={setHintText}
          />
        );
      })()}
      {fxWindows.map((w, i) => {
        const fx = effectInSlot(w.bus, w.slot);
        const desc = fx ? effectPlugins.find((p) => p.id === fx.plugin_id) : undefined;
        if (!fx || !desc || fx.plugin_id !== w.pluginId) return null;
        const fed = w.bus === 0 ? [] : project.channels.filter((c) => c.mixer_track === w.bus);
        const busLabel =
          w.bus === 0
            ? "Master"
            : fed.length === 0
              ? `Insert ${w.bus}`
              : fed.length === 1
                ? `${fed[0].name} (Ins ${w.bus})`
                : `${fed[0].name} +${fed.length - 1} (Ins ${w.bus})`;
        return (
          <EffectWindow
            key={`${w.bus}:${w.slot}`}
            bus={w.bus}
            slot={w.slot}
            index={i}
            busLabel={busLabel}
            fx={fx}
            desc={desc}
            sidechain={
              takesSidechain(fx.plugin_id) && (
                <SidechainPicker
                  bus={w.bus}
                  slot={w.slot}
                  source={fx.sidechain ?? null}
                  channels={project.channels}
                  mixer={project.mixer}
                  onProject={setProject}
                  onSetHint={setHintText}
                />
              )
            }
            onSetParam={handleSetFxParam}
            onSetEnabled={handleSetFxEnabled}
            onSetMix={handleSetFxMix}
            onClose={() => closeFxWindow(w.bus, w.slot)}
            onSetHint={setHintText}
          />
        );
      })}
      {paramWindowChannel !== null && (() => {
        const ch = project.channels.find((c) => c.id === paramWindowChannel);
        const desc = ch && [...plugins, ...discoveredVst].find((p) => p.id === ch.plugin_id);
        if (!ch || !desc) return null;
        if (desc.params.length === 0) return null;
        return (
          <ParamWindow
            key={ch.id}
            index={0}
            title={ch.name}
            subtitle="No plugin window · parameters"
            params={desc.params}
            values={ch.param_values}
            automation={(param) => ({ kind: "channel_param", channel: ch.id, param })}
            onSetParam={(id, v) => handleSetChannelParam(ch.id, id, v)}
            onClose={() => setParamWindowChannel(null)}
            onSetHint={setHintText}
          />
        );
      })()}
    </div>
    </AutomationMenuProvider>
    </PaneFocusContext.Provider>
  );
};
