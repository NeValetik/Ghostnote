/**
 * Which keys run which command. Commands come with default shortcuts; the user's own replace them
 * and are kept separately, so a changed default still reaches everyone who didn't touch it.
 *
 * A shortcut is written `Mod+Shift+P`, where `Mod` is Cmd on a Mac and Ctrl elsewhere. A command can
 * have several, separated by spaces. Keys are read by position, so they work in any keyboard layout.
 */
import { useSyncExternalStore } from "react";
import { allCommands, type AppCommand } from "./commandStore";

const KEY = "ghostnote.keybindings.v1";
export const isMac = typeof navigator !== "undefined" && /Mac/.test(navigator.platform);

export type Bindings = Record<string, string>;

const NAMED: Record<string, string> = {
  Comma: ",",
  Period: ".",
  Slash: "/",
  Semicolon: ";",
  Quote: "'",
  Backquote: "`",
  Backslash: "\\",
  Minus: "-",
  Equal: "=",
  BracketLeft: "[",
  BracketRight: "]",
  ArrowUp: "Up",
  ArrowDown: "Down",
  ArrowLeft: "Left",
  ArrowRight: "Right",
};
const MODIFIER = /^(Control|Shift|Alt|Meta|OS|CapsLock|Fn)/;
const PLAIN = /^(Space|Enter|Tab|Escape|Backspace|Delete|Insert|Home|End|PageUp|PageDown|F\d{1,2}|Numpad\w+)$/;

type KeyLike = Pick<KeyboardEvent, "code" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey">;

/** The shortcut a key press stands for, or null while only modifiers are down. */
export function chordOf(e: KeyLike, mac = isMac): string | null {
  if (!e.code || MODIFIER.test(e.code)) return null;
  const key = NAMED[e.code] ?? /^(?:Key|Digit)(\w)$/.exec(e.code)?.[1] ?? (PLAIN.test(e.code) ? e.code : null);
  if (!key) return null;
  const mods = [(mac ? e.metaKey : e.ctrlKey) && "Mod", mac ? e.ctrlKey && "Ctrl" : e.metaKey && "Meta", e.altKey && "Alt", e.shiftKey && "Shift"];
  return [...mods.filter(Boolean), key].join("+");
}

/** The same shortcut in one fixed order of modifiers. */
export function normalize(shortcut: string): string {
  const parts = shortcut.split("+");
  const key = parts[parts.length - 1];
  return [...["Mod", "Ctrl", "Meta", "Alt", "Shift"].filter((m) => parts.slice(0, -1).includes(m)), key].join("+");
}

function load(): Bindings {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    if (!raw || typeof raw !== "object") return {};
    return Object.fromEntries(Object.entries(raw).filter((e): e is [string, string] => typeof e[1] === "string"));
  } catch {
    return {};
  }
}

let own: Bindings = load();
const listeners = new Set<() => void>();

function store(next: Bindings) {
  own = next;
  try {
    localStorage.setItem(KEY, JSON.stringify(next));
  } catch {
    /* storage unavailable: the shortcuts hold until the app closes */
  }
  listeners.forEach((l) => l());
}

/** An empty shortcut leaves the command without one. */
export const setBinding = (id: string, shortcut: string) => store({ ...own, [id]: shortcut });
export function resetBinding(id: string) {
  const next = { ...own };
  delete next[id];
  store(next);
}
export const resetBindings = () => store({});
export const useOwnBindings = (): Bindings =>
  useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => own,
  );

export const shortcutsOf = (c: Pick<AppCommand, "id" | "shortcut">): string[] => (own[c.id] ?? c.shortcut ?? "").split(" ").filter(Boolean).map(normalize);

/** The first shortcut of a command, for menus and tooltips. */
export function shortcutFor(id: string): string | undefined {
  const c = allCommands().find((x) => x.id === id);
  return c && shortcutsOf(c)[0];
}

export function commandForChord(chord: string): AppCommand | undefined {
  const all = allCommands();
  // The user's own shortcuts win over defaults that use the same keys.
  return all.find((c) => c.id in own && shortcutsOf(c).includes(chord)) ?? all.find((c) => shortcutsOf(c).includes(chord));
}

/** Other commands that use one of these shortcuts. */
export const conflictsOf = (id: string, shortcuts: string[]): AppCommand[] =>
  allCommands().filter((c) => c.id !== id && shortcutsOf(c).some((s) => shortcuts.includes(s)));

export function formatShortcut(shortcut: string): string {
  const parts = shortcut.split("+");
  if (!isMac) return parts.map((p) => (p === "Mod" ? "Ctrl" : p)).join("+");
  const signs: Record<string, string> = { Mod: "⌘", Shift: "⇧", Alt: "⌥", Ctrl: "⌃", Up: "↑", Down: "↓", Left: "←", Right: "→" };
  return parts.map((p) => signs[p] ?? p).join("");
}

/** Runs the command a key press belongs to. Returns whether there was one. */
export function runShortcut(e: KeyboardEvent, typing: boolean): boolean {
  const chord = chordOf(e);
  const command = chord ? commandForChord(chord) : undefined;
  if (!command || (typing && !command.whileTyping)) return false;
  e.preventDefault();
  if (!e.repeat || command.repeats) command.run();
  return true;
}
