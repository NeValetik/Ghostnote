import { allCommands, runCommand } from "./commandStore";
import { shortcutsOf } from "./keybindings";
import { dialogDefs, openDialog } from "../dialogs/dialogStore";

/** One thing that can be searched for and run: a command, a dialog, or one field of a dialog. */
export interface Action {
  /** `command:view.mixer`, `dialog:settings` or `dialog:settings#autosave.interval`. */
  id: string;
  title: string;
  group: string;
  keywords: string;
  shortcut?: string;
  checked?: boolean;
}

/** Everything that can be done right now. Plain data, so an assistant can be given the same list. */
export function listActions(): Action[] {
  const commands = allCommands().filter((c) => !c.hidden).map((c) => ({
    id: `command:${c.id}`,
    title: c.title,
    group: c.group,
    keywords: c.keywords ?? "",
    shortcut: shortcutsOf(c)[0],
    checked: c.checked,
  }));
  const dialogs = dialogDefs()
    .filter((d) => !d.hidden)
    .flatMap((d) => [
      { id: `dialog:${d.id}`, title: d.title, group: "Open", keywords: d.keywords ?? "" },
      ...(d.fields ?? []).map((f) => ({ id: `dialog:${d.id}#${f.id}`, title: f.label, group: d.title, keywords: f.keywords ?? "" })),
    ]);
  return [...commands, ...dialogs];
}

/** Runs an action by id. Resolves to false if it doesn't exist or didn't open. */
export async function runAction(id: string): Promise<boolean> {
  if (id.startsWith("command:")) return runCommand(id.slice(8));
  if (!id.startsWith("dialog:")) return false;
  const [dialog, field] = id.slice(7).split("#");
  return openDialog(dialog, { field });
}
