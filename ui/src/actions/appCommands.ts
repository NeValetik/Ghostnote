import type { DockPanelId } from "../components/DockWorkspace";
import type { PluginDescriptor } from "../types";
import { openAbout } from "../components/AboutDialog";
import { openDialog } from "../dialogs/dialogStore";
import { getSetting, setSetting, SETTINGS } from "../settings/settings";
import type { AppCommand } from "./commandStore";
import { openPopup, type PopupId } from "./popups";

/** What the commands act on. `App` provides it. */
export interface AppCommandContext {
  shown: Record<DockPanelId, boolean>;
  toggle: Record<DockPanelId, () => void>;
  /** Opens a panel; one that is open stays open. */
  show: (id: DockPanelId) => void;
  songMode: boolean;
  metronome: boolean;
  qwerty: boolean;
  plugins: PluginDescriptor[];
  undo: () => void;
  redo: () => void;
  play: () => void;
  stop: () => void;
  record: () => void;
  setSongMode: (song: boolean) => void;
  toggleMetronome: () => void;
  showEditor: (mode: "playlist" | "roll") => void;
  /** From the playlist to the piano roll and back. */
  switchEditor: () => void;
  toggleRackView: () => void;
  resetLayout: () => void;
  newProject: () => void;
  loadStarter: () => void;
  importMidi: () => void;
  exportMidi: (patternOnly: boolean) => void;
  clonePattern: () => void;
  clearPattern: () => void;
  addChannel: (pluginId: string) => void;
  rescanPlugins: () => void;
  /** Goes to the next (1) or previous (-1) pattern. */
  stepPattern: (by: number) => void;
  patternSteps: number;
  setPatternSteps: (steps: number) => void;
  deletePattern: () => void;
  /** The selected channel. */
  channel?: { muted: boolean; solo: boolean; toggleMute: () => void; toggleSolo: () => void; duplicate: () => void; remove: () => void; openPlugin: () => void; openRoll: () => void; frozen: boolean; freeze: () => void; unfreeze: () => void };
  /** Stops the freeze that is running, if there is one. */
  cancelFreeze?: () => void;
  /** Plays the whole song again, if only a part of it repeats. */
  clearSongLoop?: () => void;
  exporting: boolean;
  cancelExport: () => void;
  /** Opens the folder of the last export, if there was one. */
  showExport?: () => void;
  editorExpanded: boolean;
  toggleEditorExpanded: () => void;
  addSampleFolder: () => void;
  recordSettings: () => void;
  recordingNotes: boolean;
  recordNotes: () => void;
  resetLoudness: () => void;
  /** Moves the song to the next (1) or previous (-1) marker. */
  stepMarker: (by: 1 | -1) => void;
  /** Adds a change of tempo or time signature, and opens the window to set it. */
  addTimeChange: () => void;
  undoAgent: () => void;
  /** Songs of the browser demo. */
  demos: { title: string; load: () => void }[];
  /** Project files; the browser demo has none. */
  files?: { create: () => void; open: () => void; save: () => void; saveAs: () => void; importFolder: () => void };
}

/** What the built-in instruments and our own plugins are called by those who look for them. */
const INSTRUMENT_WORDS: Record<string, string> = {
  "org.depeche.kick": "drum bass бочка барабан кик",
  "org.depeche.snare": "drum малый барабан снейр",
  "org.depeche.hihat": "drum cymbal хэт хай-хэт тарелка",
  "org.depeche.clap": "drum hands хлопок клэп",
  "org.depeche.tom": "drum toms fill том томы барабан",
  "org.depeche.cymbal": "drum crash ride splash china тарелка крэш райд",
  "org.depeche.percussion": "drum rimshot cowbell wood block shaker tambourine conga triangle перкуссия римшот ковбелл шейкер бубен конга треугольник",
  "org.depeche.sub-synth": "bass lead pad синтезатор бас",
  "org.depeche.pluck": "guitar string гитара струна",
  "ext.vst3.ghostnote-orchestra":
    "strings violin cello flute oboe clarinet trumpet horn trombone tuba timpani harp piano organ choir brass woodwind symphony оркестр струнные скрипка виолончель флейта гобой кларнет труба валторна тромбон туба литавры арфа пианино орган хор духовые симфонический",
};

const PANELS: { id: DockPanelId; title: string; shortcut?: string; keywords: string }[] = [
  { id: "browser", title: "Browser", shortcut: "Mod+B Alt+F8", keywords: "samples sounds plugins браузер сэмплы звуки" },
  { id: "rack", title: "Channel rack", keywords: "steps sequencer drums каналы шаги" },
  { id: "editor", title: "Playlist / Piano roll window", keywords: "composition плейлист окно" },
  { id: "mixer", title: "Mixer", shortcut: "F9 Mod+J", keywords: "volume effects faders микшер громкость эффекты" },
  { id: "device", title: "Synth controls", keywords: "device rack knobs синтезатор ручки" },
  { id: "edits", title: "Edit history", keywords: "undo steps changes история изменений откат отмена" },
  { id: "git", title: "Versions", shortcut: "Mod+Shift+G", keywords: "source control branch history версии ветки" },
  { id: "meters", title: "Meters", keywords: "loudness lufs spectrum громкость спектр" },
];

/** Opens a note tool in the piano roll. */
const rollTool = (c: AppCommandContext, id: PopupId) => {
  c.showEditor("roll");
  openPopup(id);
};

const zoomBy = (steps: number) => {
  const { min, max, step } = SETTINGS["appearance.zoom"];
  setSetting("appearance.zoom", Math.max(min, Math.min(max, getSetting("appearance.zoom") + steps * step)));
};

/** Opens a menu of the status bar, bringing the bar back if it is off. */
const fromStatusBar = (id: PopupId) => {
  setSetting("layout.statusBar", true);
  openPopup(id);
};

/** For guides and other callers that need a panel to be there, whatever its state is now. */
const SHOW: { id: string; panel: DockPanelId }[] = [
  { id: "view.showBrowser", panel: "browser" },
  { id: "view.showRack", panel: "rack" },
  { id: "view.showMixer", panel: "mixer" },
  { id: "view.showMeters", panel: "meters" },
  { id: "view.showHistory", panel: "git" },
  { id: "view.showEdits", panel: "edits" },
];

export function appCommands(c: AppCommandContext): AppCommand[] {
  const files: AppCommand[] = c.files
    ? [
        { id: "file.create", title: "New project…", group: "File", keywords: "create gnote новый проект", run: c.files.create },
        { id: "file.open", title: "Open project…", group: "File", keywords: "gnote load открыть проект", shortcut: "Mod+O", run: c.files.open },
        { id: "file.save", title: "Save", group: "File", keywords: "gnote сохранить", shortcut: "Mod+S", whileTyping: true, run: c.files.save },
        { id: "file.saveAs", title: "Save as…", group: "File", keywords: "copy сохранить как", shortcut: "Mod+Shift+S", run: c.files.saveAs },
        { id: "file.importFolder", title: "Import project folder…", group: "File", keywords: "old импорт папки", run: c.files.importFolder },
      ]
    : [];
  const ch = c.channel;
  const channel: AppCommand[] = ch
    ? [
        { id: "channel.mute", title: "Mute selected channel", group: "Channel", keywords: "silence выключить канал заглушить мьют", checked: ch.muted, run: ch.toggleMute },
        { id: "channel.solo", title: "Solo selected channel", group: "Channel", keywords: "only соло только канал", checked: ch.solo, run: ch.toggleSolo },
        { id: "channel.duplicate", title: "Duplicate selected channel", group: "Channel", keywords: "copy clone дублировать копировать канал", run: ch.duplicate },
        { id: "channel.freeze", title: ch.frozen ? "Freeze the selected channel again" : "Freeze the selected channel", group: "Channel", keywords: "bounce render audio cpu performance flatten заморозить заморозка канал дорожку в аудио процессор нагрузка", run: ch.freeze },
        ...(ch.frozen ? [{ id: "channel.unfreeze", title: "Unfreeze the selected channel", group: "Channel", keywords: "thaw live instrument разморозить канал дорожку вернуть инструмент", run: ch.unfreeze }] : []),
        ...(c.cancelFreeze ? [{ id: "channel.cancelFreeze", title: "Cancel freezing", group: "Channel", keywords: "stop отменить остановить заморозку", run: c.cancelFreeze }] : []),
        { id: "channel.remove", title: "Remove selected channel", group: "Channel", keywords: "delete удалить убрать канал", run: ch.remove },
        { id: "channel.plugin", title: "Open the selected channel's plugin", group: "Channel", keywords: "vst synth window editor открыть плагин инструмент окно", run: ch.openPlugin },
        { id: "channel.roll", title: "Open the selected channel in the piano roll", group: "Channel", keywords: "notes edit открыть ноты канала канал пианоролл", run: ch.openRoll },
      ]
    : [];
  return [
    // The windows themselves are in the search already, as dialogs.
    { id: "app.search", title: "Search commands, windows and settings", group: "App", hidden: true, shortcut: "Mod+K Mod+Shift+P F1", whileTyping: true, run: () => void openDialog("search") },
    { id: "app.settings", title: "Settings", group: "App", hidden: true, shortcut: "Mod+,", whileTyping: true, run: () => void openDialog("settings") },
    { id: "app.shortcuts", title: "Keyboard shortcuts", group: "App", hidden: true, shortcut: "Mod+Alt+K", whileTyping: true, run: () => void openDialog("shortcuts") },
    ...files,
    { id: "file.newUnsaved", title: "New unsaved project", group: "File", keywords: "empty blank новый пустой", userOnly: true, run: c.newProject },
    { id: "file.starter", title: "Load starter beat", group: "File", keywords: "example пример бит", userOnly: true, run: c.loadStarter },
    { id: "file.importMidi", title: "Import MIDI…", group: "File", keywords: "mid импорт миди", run: c.importMidi },
    { id: "file.exportMidi", title: "Export song as MIDI…", group: "File", keywords: "mid экспорт миди", run: () => c.exportMidi(false) },
    { id: "file.exportPatternMidi", title: "Export pattern as MIDI…", group: "File", keywords: "mid экспорт паттерн", run: () => c.exportMidi(true) },
    { id: "file.rename", title: "Rename project", group: "File", keywords: "name title переименовать название проект", run: () => document.querySelector<HTMLInputElement>(".tb-project")?.focus() },
    { id: "export.wav", title: "Export song as WAV…", group: "File", keywords: "render lossless экспорт вав сохранить звук", run: () => void openDialog("export", { args: { format: "wav" } }) },
    { id: "export.mp3", title: "Export song as MP3…", group: "File", keywords: "render экспорт мп3 сохранить звук", run: () => void openDialog("export", { args: { format: "mp3" } }) },
    { id: "export.stems", title: "Export stems…", group: "File", keywords: "tracks wav separate экспорт стемы дорожки по отдельности", run: () => void openDialog("export", { args: { format: "stems" } }) },
    ...(c.exporting ? [{ id: "export.show", title: "Show the running export", group: "File", keywords: "progress percent background прогресс экспорта фоновый", run: () => void openDialog("export") }] : []),
    ...(c.exporting ? [{ id: "export.cancel", title: "Cancel the running export", group: "File", keywords: "stop отменить остановить экспорт", run: c.cancelExport }] : []),
    ...(c.showExport ? [{ id: "export.folder", title: "Show the exported file in its folder", group: "File", keywords: "explorer finder open last render открыть папку экспорт файл", run: c.showExport }] : []),
    ...c.demos.map((d, i) => ({ id: `file.demo${i + 1}`, title: `Load demo: ${d.title}`, group: "File", keywords: "example song демо пример песня", userOnly: true, run: d.load })),
    { id: "edit.undo", title: "Undo", group: "Edit", keywords: "back отменить откатить", shortcut: "Mod+Z", repeats: true, run: c.undo },
    { id: "edit.redo", title: "Redo", group: "Edit", keywords: "forward повторить вернуть", shortcut: "Mod+Shift+Z Mod+Y", repeats: true, run: c.redo },
    { id: "edit.clonePattern", title: "Clone pattern", group: "Edit", keywords: "duplicate копировать паттерн", run: c.clonePattern },
    { id: "edit.clearPattern", title: "Clear pattern", group: "Edit", keywords: "empty очистить паттерн", run: c.clearPattern },
    { id: "edit.undoAgent", title: "Undo agent changes", group: "Edit", keywords: "claude ai отменить изменения агента клод ии", run: c.undoAgent },
    { id: "pattern.next", title: "Next pattern", group: "Pattern", keywords: "switch следующий паттерн", run: () => c.stepPattern(1) },
    { id: "pattern.previous", title: "Previous pattern", group: "Pattern", keywords: "switch back предыдущий паттерн", run: () => c.stepPattern(-1) },
    { id: "pattern.delete", title: "Delete pattern", group: "Pattern", keywords: "remove удалить паттерн", run: c.deletePattern },
    ...[16, 32].map((n) => ({ id: `pattern.steps${n}`, title: `Pattern length: ${n} steps`, group: "Pattern", keywords: "bars size длина паттерна шаги такты", checked: c.patternSteps === n, run: () => c.setPatternSteps(n) })),
    ...channel,
    { id: "transport.play", title: "Play / pause", group: "Transport", keywords: "start играть пауза", shortcut: "Space", run: c.play },
    { id: "transport.stop", title: "Stop", group: "Transport", keywords: "стоп", run: c.stop },
    { id: "transport.record", title: "Record", group: "Transport", keywords: "microphone take запись микрофон", shortcut: "Shift+R", userOnly: true, run: c.record },
    { id: "transport.recordNotes", title: "Record notes into the pattern", group: "Transport", keywords: "midi keyboard overdub live записать ноты миди клавиатура запись в паттерн", shortcut: "Shift+N", userOnly: true, checked: c.recordingNotes, run: c.recordNotes },
    { id: "transport.songMode", title: "Play the whole song", group: "Transport", keywords: "pattern mode режим песни", shortcut: "L", checked: c.songMode, run: () => c.setSongMode(!c.songMode) },
    ...(c.clearSongLoop ? [{ id: "transport.clearLoop", title: "Stop repeating a part of the song", group: "Transport", keywords: "loop selection range clear whole цикл повтор выделение сбросить вся песня", run: c.clearSongLoop }] : []),
    { id: "transport.metronome", title: "Metronome", group: "Transport", keywords: "click метроном", checked: c.metronome, run: c.toggleMetronome },
    { id: "transport.recordSettings", title: "Recording settings…", group: "Transport", keywords: "microphone input level count-in monitor loop voice effects timing latency микрофон вход отсчёт слышать себя эффекты голоса задержка запись настройки", run: c.recordSettings },
    { id: "transport.audioOutput", title: "Choose audio output…", group: "Transport", keywords: "speakers headphones device sound card звук вывод колонки наушники устройство", run: () => fromStatusBar("audio-output") },
    { id: "transport.midiInput", title: "Choose MIDI input…", group: "Transport", keywords: "keyboard controller миди клавиатура контроллер вход", run: () => fromStatusBar("midi-input") },
    { id: "transport.qwerty", title: "Computer keyboard as piano", group: "Transport", keywords: "typing notes qwerty клавиатура компьютера играть ноты пианино", checked: c.qwerty, run: () => setSetting("input.qwerty", !c.qwerty) },
    { id: "view.playlist", title: "Show playlist", group: "View", keywords: "arrangement composition плейлист", shortcut: "F5", run: () => c.showEditor("playlist") },
    { id: "view.roll", title: "Show piano roll", group: "View", keywords: "notes melody ноты мелодия", run: () => c.showEditor("roll") },
    { id: "view.switchEditor", title: "Switch between playlist and piano roll", group: "View", keywords: "toggle плейлист ноты переключить", shortcut: "F7", run: c.switchEditor },
    { id: "view.rackOnly", title: "Channel rack full screen", group: "View", keywords: "steps каналы на весь экран", shortcut: "F6", run: c.toggleRackView },
    ...PANELS.map((p) => ({ id: `view.${p.id}`, title: p.title, group: "View", keywords: p.keywords, shortcut: p.shortcut, checked: c.shown[p.id], run: c.toggle[p.id] })),
    ...SHOW.map(({ id, panel }) => ({ id, title: `Show ${PANELS.find((p) => p.id === panel)!.title.toLowerCase()}`, group: "View", hidden: true, run: () => c.show(panel) })),
    { id: "view.showPlaylist", title: "Show playlist", group: "View", hidden: true, run: () => c.showEditor("playlist") },
    { id: "view.showPianoRoll", title: "Show piano roll", group: "View", hidden: true, run: () => c.showEditor("roll") },
    { id: "view.expandEditor", title: "Playlist or piano roll full screen", group: "View", keywords: "maximize expand focus на весь экран развернуть плейлист ноты", checked: c.editorExpanded, run: c.toggleEditorExpanded },
    { id: "playlist.automation", title: "Add automation…", group: "Add", keywords: "volume pan knob curve lane автоматизация кривая громкость", run: () => { c.showEditor("playlist"); openPopup("automation"); } },
    { id: "playlist.marker", title: "Add song marker", group: "Add", keywords: "section part intro verse chorus drop маркер метка часть песни куплет припев интро", run: () => { c.showEditor("playlist"); openPopup("song-marker"); } },
    { id: "playlist.timeChange", title: "Add tempo or time signature change", group: "Add", keywords: "bpm speed faster slower meter 3/4 6/8 tempo map добавить смену темпа смена размера темп размер быстрее медленнее", run: c.addTimeChange },
    { id: "playlist.nextMarker", title: "Go to the next song part", group: "Transport", keywords: "marker section jump verse chorus следующая часть песни маркер", run: () => c.stepMarker(1) },
    { id: "playlist.prevMarker", title: "Go to the previous song part", group: "Transport", keywords: "marker section jump back предыдущая часть песни маркер", run: () => c.stepMarker(-1) },
    { id: "roll.chords", title: "Make chords from notes…", group: "Piano roll", keywords: "triad seventh harmony major minor аккорд аккорды гармония трезвучие", run: () => rollTool(c, "roll-chords") },
    { id: "roll.arp", title: "Arpeggiate notes…", group: "Piano roll", keywords: "arpeggio arpeggiator up down арпеджио арпеджиатор", run: () => rollTool(c, "roll-arp") },
    { id: "roll.strum", title: "Strum chords…", group: "Piano roll", keywords: "guitar spread roll перебор бой гитара разнести аккорд струм", run: () => rollTool(c, "roll-strum") },
    { id: "roll.humanize", title: "Humanize notes…", group: "Piano roll", keywords: "random timing velocity groove оживить очеловечить живая игра случайно хуманайз", run: () => rollTool(c, "roll-humanize") },
    { id: "meters.reset", title: "Reset loudness reading", group: "View", keywords: "lufs meters integrated сбросить громкость измеритель", run: c.resetLoudness },
    { id: "view.zoomIn", title: "Zoom in", group: "View", keywords: "bigger scale крупнее масштаб", shortcut: "Mod+= Mod+Shift+=", whileTyping: true, repeats: true, run: () => zoomBy(1) },
    { id: "view.zoomOut", title: "Zoom out", group: "View", keywords: "smaller scale мельче масштаб", shortcut: "Mod+-", whileTyping: true, repeats: true, run: () => zoomBy(-1) },
    { id: "view.zoomReset", title: "Reset zoom", group: "View", keywords: "scale 100 масштаб сбросить", shortcut: "Mod+0", whileTyping: true, run: () => setSetting("appearance.zoom", SETTINGS["appearance.zoom"].default) },
    { id: "view.browserSide", title: "Move the browser to the other side", group: "View", keywords: "sidebar left right position боковая панель", run: () => setSetting("layout.browserSide", getSetting("layout.browserSide") === "left" ? "right" : "left") },
    { id: "view.resetLayout", title: "Reset window layout", group: "View", keywords: "default windows сбросить окна", run: c.resetLayout },
    { id: "app.news", title: "What's new", group: "App", keywords: "changelog version updates что нового изменения обновления", run: () => openAbout("news") },
    { id: "browser.addFolder", title: "Add sample folder…", group: "Add", keywords: "sounds pack import library добавить папку сэмплы звуки семплы", run: c.addSampleFolder },
    { id: "plugins.rescan", title: "Rescan plugins", group: "Plugins", keywords: "vst search найти плагины", run: c.rescanPlugins },
    ...c.plugins.map((p) => ({ id: `add.${p.id}`, title: `Add ${p.name}`, group: "Add", keywords: `instrument channel добавить инструмент ${INSTRUMENT_WORDS[p.id] ?? ""}`, run: () => c.addChannel(p.id) })),
  ];
}
