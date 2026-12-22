import { useEffect } from "react";

/**
 * Everything the app can do, by id. Menus, shortcuts, the command search, guides and (later) an
 * assistant all run the same commands.
 */
export interface AppCommand {
  id: string;
  title: string;
  /** Where it belongs: "File", "View", ... */
  group: string;
  /** More words to find it by, in any language. */
  keywords?: string;
  /** The default keys, as in `keybindings.ts`: `Mod+Shift+P`, or several separated by spaces. */
  shortcut?: string;
  /** For on/off commands: the current state. */
  checked?: boolean;
  /** Can be run by id but isn't listed in the search. */
  hidden?: boolean;
  /** Agents can't run it: it uses the microphone, or drops work that undo can't bring back. */
  userOnly?: boolean;
  /** Its keys also work while a text field has the focus. */
  whileTyping?: boolean;
  /** Holding the keys runs it again and again. */
  repeats?: boolean;
  run: () => void;
}

const sources = new Map<string, AppCommand[]>();

/** Sets the commands one part of the app offers, replacing what it offered before. */
export function provideCommands(source: string, list: AppCommand[]) {
  sources.set(source, list);
}

/** Commands of a component that is only sometimes on screen. */
export function useCommands(source: string, list: AppCommand[]) {
  useEffect(() => {
    provideCommands(source, list);
    return () => {
      // Another one with the same source may have taken over already.
      if (sources.get(source) === list) sources.delete(source);
    };
  });
}

export const allCommands = (): AppCommand[] => [...sources.values()].flat();

export function runCommand(id: string): boolean {
  const command = allCommands().find((c) => c.id === id);
  command?.run();
  return command !== undefined;
}
