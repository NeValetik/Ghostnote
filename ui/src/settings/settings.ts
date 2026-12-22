import { useSyncExternalStore } from "react";

/**
 * All settings, described once. The Settings window and the command search are built from this list,
 * so a new setting only needs an entry here and a `useSetting` where it matters.
 */
interface Base<T> {
  section: string;
  label: string;
  description: string;
  /** More words to find it by, in any language. */
  keywords?: string;
  default: T;
}
interface ToggleSetting extends Base<boolean> {
  type: "toggle";
}
interface ChoiceSetting extends Base<string> {
  type: "choice";
  options: { value: string; label: string }[];
  /** Shown as dots of the accent colours instead of words. */
  swatches?: boolean;
}
interface NumberSetting extends Base<number> {
  type: "number";
  min: number;
  max: number;
  step: number;
  unit: string;
}
export type SettingDef = ToggleSetting | ChoiceSetting | NumberSetting;

const toggle = (d: Omit<ToggleSetting, "type">): ToggleSetting => ({ type: "toggle", ...d });
const choice = (d: Omit<ChoiceSetting, "type">): ChoiceSetting => ({ type: "choice", ...d });
const number = (d: Omit<NumberSetting, "type">): NumberSetting => ({ type: "number", ...d });

export const SETTINGS = {
  "appearance.corners": choice({
    section: "Appearance",
    label: "Corners",
    description: "Soft rounded windows and controls, or the compact square look.",
    keywords: "rounded radius design углы скругления округлость дизайн",
    default: "round",
    options: [
      { value: "round", label: "Rounded" },
      { value: "compact", label: "Compact" },
    ],
  }),
  "appearance.accent": choice({
    section: "Appearance",
    label: "Accent color",
    description: "Used for what is playing, selected or can be pressed, and for notes and waveforms.",
    keywords: "theme colour violet blue teal green amber rose тема цвет акцент оформление",
    default: "violet",
    swatches: true,
    options: [
      { value: "violet", label: "Violet" },
      { value: "blue", label: "Blue" },
      { value: "teal", label: "Teal" },
      { value: "green", label: "Green" },
      { value: "amber", label: "Amber" },
      { value: "rose", label: "Rose" },
    ],
  }),
  "appearance.motion": toggle({
    section: "Appearance",
    label: "Animations",
    description: "Short transitions when windows and menus open.",
    keywords: "motion transitions анимация",
    default: true,
  }),
  "appearance.zoom": number({
    section: "Appearance",
    label: "Zoom",
    description: "The size of everything in the window. Desktop app only; in a browser, use the browser's zoom.",
    keywords: "scale size font bigger smaller масштаб размер шрифт крупнее",
    default: 100,
    min: 70,
    max: 160,
    step: 10,
    unit: "%",
  }),
  "layout.browserSide": choice({
    section: "Layout",
    label: "Browser side",
    description: "Where the browser, and the windows stacked with it, sit.",
    keywords: "sidebar left right position боковая панель сторона слева справа браузер",
    default: "left",
    options: [
      { value: "left", label: "Left" },
      { value: "right", label: "Right" },
    ],
  }),
  "layout.statusBar": toggle({
    section: "Layout",
    label: "Status bar",
    description: "The line at the bottom with hints, MIDI and the sound output.",
    keywords: "bottom hints строка состояния",
    default: true,
  }),
  "startup.reopen": toggle({
    section: "Startup",
    label: "Reopen the last project",
    description: "Opens the project file you worked on last. Otherwise Ghostnote starts with an empty beat.",
    keywords: "restore recent open last запуск последний проект открыть",
    default: true,
  }),
  "autosave.enabled": toggle({
    section: "Saving",
    label: "Autosave a recovery copy",
    description: "Keeps a copy of unsaved work, so a crash loses nothing. Your project file is not touched.",
    keywords: "backup crash recovery автосохранение восстановление",
    default: true,
  }),
  "autosave.interval": number({
    section: "Saving",
    label: "Copy every",
    description: "How often unsaved changes are copied.",
    keywords: "autosave interval seconds интервал автосохранения",
    default: 20,
    min: 5,
    max: 300,
    step: 5,
    unit: "s",
  }),
  "autosave.projectFile": toggle({
    section: "Saving",
    label: "Also save the project file",
    description: "Each time, save into the open .gnote file as well, as if you pressed Save.",
    keywords: "autosave file автосохранение файл",
    default: false,
  }),
  "export.sound": toggle({
    section: "Export",
    label: "Sound when an export ends",
    description: "A short chime when the file is ready, and a lower one if something went wrong. Never while you record sound.",
    keywords: "chime notification done finished bell alert render звук сигнал уведомление экспорт готов закончен",
    default: true,
  }),
  "history.limit": number({
    section: "Saving",
    label: "Undo steps to keep",
    description: "More steps use more memory.",
    keywords: "undo history limit отмена история шаги",
    default: 200,
    min: 20,
    max: 1000,
    step: 20,
    unit: "steps",
  }),
  "playlist.follow": toggle({
    section: "Playlist",
    label: "Follow the playhead",
    description: "Turns the page when the song plays past the edge of the view.",
    keywords: "scroll autoscroll playback прокрутка курсор воспроизведение",
    default: true,
  }),
  "playlist.trail": toggle({
    section: "Playlist",
    label: "Light trail behind the playhead",
    description: "The playhead leaves a streak of light while it plays, in the playlist and the piano roll.",
    keywords: "tail glow streak speed line cursor stream motion след хвост курсор свечение линия воспроизведения стрим",
    default: true,
  }),
  "roll.preview": toggle({
    section: "Piano roll",
    label: "Play notes while editing",
    description: "You hear a note when you draw, click or move it.",
    keywords: "audition sound notes звук нот прослушивание",
    default: true,
  }),
  "roll.ghosts": toggle({
    section: "Piano roll",
    label: "Notes of other channels",
    description: "Shows them in grey behind the ones you edit.",
    keywords: "ghost notes призрачные ноты других каналов",
    default: true,
  }),
  "roll.snap": choice({
    section: "Piano roll",
    label: "Starting grid",
    description: "What notes snap to when Ghostnote starts. The piano roll's toolbar changes it for now.",
    keywords: "snap quantize step сетка привязка",
    default: "1",
    options: [
      { value: "4", label: "1/4" },
      { value: "2", label: "1/8" },
      { value: "1", label: "1/16" },
      { value: "0.5", label: "1/32" },
    ],
  }),
  "browser.preview": toggle({
    section: "Browser",
    label: "Play sounds on click",
    description: "Off, a sound only plays from the play button under the list.",
    keywords: "audition sample preview прослушивание сэмплов",
    default: true,
  }),
  "input.qwerty": toggle({
    section: "Keyboard",
    label: "Play notes from the computer keyboard",
    description: "The letter rows play the selected instrument.",
    keywords: "typing keyboard piano клавиатура ноты",
    default: true,
  }),
  "input.octave": number({
    section: "Keyboard",
    label: "Starting octave",
    description: "The octave of the lower letter row when Ghostnote starts. [ and ] change it while you play.",
    keywords: "octave октава",
    default: 3,
    min: 1,
    max: 6,
    step: 1,
    unit: "",
  }),
  "notes.quantize": choice({
    section: "Keyboard",
    label: "Snap recorded notes",
    description: "Moves the start of each note you record to the nearest line of the grid. Their length stays as played.",
    keywords: "quantize record midi timing grid квантизация запись нот выровнять сетка",
    default: "1",
    options: [
      { value: "0", label: "Off" },
      { value: "0.5", label: "1/32" },
      { value: "1", label: "1/16" },
      { value: "2", label: "1/8" },
      { value: "4", label: "1/4" },
    ],
  }),
  "notes.recordBars": choice({
    section: "Keyboard",
    label: "Record notes over",
    description: "How long the pattern loops while you record notes. A pattern that is longer keeps its own length.",
    keywords: "length bars loop pattern record midi длина такты цикл запись нот",
    default: "0",
    options: [
      { value: "0", label: "The pattern" },
      { value: "2", label: "2 bars" },
      { value: "4", label: "4 bars" },
      { value: "8", label: "8 bars" },
    ],
  }),
} satisfies Record<string, SettingDef>;

/** Rows of the Settings window that open another window instead of holding a value. */
export const SETTING_LINKS = [
  {
    id: "diagnostics.open",
    section: "Diagnostics",
    label: "Diagnostics",
    description: "Load of each plugin, plugins that failed or are blocked, safe mode, and a report for a bug.",
    keywords: "debug crash log performance диагностика отладка сбой журнал производительность",
    button: "Open diagnostics",
    dialog: "diagnostics",
  },
  {
    id: "agents.open",
    section: "Agents",
    label: "Agents",
    description: "Let Claude Code or another assistant work in the open project, and see what it did.",
    keywords: "claude ai mcp allow assistant клод ии агент ассистент помощник доступ",
    button: "Open agents",
    dialog: "agents",
  },
  {
    id: "guides.open",
    section: "Guides",
    label: "Guides",
    description: "Step-by-step guides on the real controls, from a first beat to automation and effects.",
    keywords: "onboarding tutorial learn help гайды обучение онбординг уроки",
    button: "Open guides",
    dialog: "guides",
  },
  {
    id: "guides.welcomeAgain",
    section: "Guides",
    label: "Welcome window",
    description: "The one shown the first time Ghostnote was opened.",
    keywords: "onboarding start first приветствие онбординг начало",
    button: "Show again",
    dialog: "welcome",
  },
] as const;

export type SettingId = keyof typeof SETTINGS;
export type SettingValue<K extends SettingId> = (typeof SETTINGS)[K]["default"] extends boolean
  ? boolean
  : (typeof SETTINGS)[K]["default"] extends number
    ? number
    : string;

const KEY = "ghostnote.settings.v1";
type Stored = Partial<Record<SettingId, boolean | string | number>>;

/** A stored value that no longer fits its setting is ignored. */
function valid(id: SettingId, value: unknown): boolean {
  const def: SettingDef = SETTINGS[id];
  if (def.type === "toggle") return typeof value === "boolean";
  if (def.type === "choice") return def.options.some((o) => o.value === value);
  return typeof value === "number" && value >= def.min && value <= def.max;
}

function load(): Stored {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Record<string, unknown>;
    return Object.fromEntries(Object.entries(raw).filter(([id, v]) => id in SETTINGS && valid(id as SettingId, v)));
  } catch {
    return {};
  }
}

let stored: Stored = load();
const listeners = new Set<() => void>();

function store(next: Stored) {
  stored = next;
  try {
    localStorage.setItem(KEY, JSON.stringify(next));
  } catch {
    /* storage unavailable: the setting holds until the app closes */
  }
  listeners.forEach((l) => l());
}

export function getSetting<K extends SettingId>(id: K): SettingValue<K> {
  return (stored[id] ?? SETTINGS[id].default) as SettingValue<K>;
}

export function setSetting<K extends SettingId>(id: K, value: SettingValue<K>) {
  if (valid(id, value)) store({ ...stored, [id]: value });
}

export const resetSettings = () => store({});

export function resetSetting(id: SettingId) {
  const next = { ...stored };
  delete next[id];
  store(next);
}

const isChanged = (id: SettingId) => stored[id] !== undefined && stored[id] !== SETTINGS[id].default;

let changedFor: Stored | null = null;
let changed: SettingId[] = [];
/** Settings that differ from their defaults, in the order of the list. */
function changedSettings(): SettingId[] {
  if (changedFor !== stored) {
    changedFor = stored;
    changed = (Object.keys(SETTINGS) as SettingId[]).filter(isChanged);
  }
  return changed;
}
export const useChangedSettings = (): SettingId[] => useSyncExternalStore(subscribeSettings, changedSettings);

export const settingsText = (): string => JSON.stringify(Object.fromEntries(changedSettings().map((id) => [id, stored[id]])), null, 2);

/** Replaces all settings with the ones in `text`. Returns what is wrong with it, and then changes nothing. */
export function applySettingsText(text: string): string | null {
  let raw: unknown;
  try {
    raw = JSON.parse(text.trim() || "{}");
  } catch (e) {
    return `This is not valid JSON: ${e instanceof Error ? e.message : String(e)}`;
  }
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return "Settings must be inside { }";
  for (const [id, value] of Object.entries(raw)) {
    if (!(id in SETTINGS)) return `There is no setting called "${id}"`;
    if (!valid(id as SettingId, value)) return `"${id}" can't be ${JSON.stringify(value)}`;
  }
  store(raw as Stored);
  return null;
}

export function subscribeSettings(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useSetting<K extends SettingId>(id: K): SettingValue<K> {
  return useSyncExternalStore(subscribeSettings, () => getSetting(id));
}
