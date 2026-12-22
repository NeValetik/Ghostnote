import { useSyncExternalStore, type ReactNode } from "react";

/**
 * Every dialog is described by a `DialogDef` and opened by id with `openDialog`. Nothing renders a
 * dialog on its own: `DialogHost` does. That is what lets the command search, guides and (later) an
 * assistant open any dialog, at the field that is wanted.
 */

/** A field that can be opened directly. Mark its element with `data-field={id}`. */
export interface DialogField {
  id: string;
  label: string;
  /** More words to find it by, in any language. */
  keywords?: string;
}

export interface DialogRenderProps<A> {
  args: A;
  close: () => void;
}

export interface DialogDef<A = unknown> {
  id: string;
  title: string;
  keywords?: string;
  fields?: DialogField[];
  /** Left out of the search, e.g. because it only makes sense at one moment. */
  hidden?: boolean;
  /** Gets what the dialog needs before it opens. `null` means: don't open. */
  prepare?: (args: Partial<A> | undefined) => A | null | Promise<A | null>;
  render: (props: DialogRenderProps<A>) => ReactNode;
}

/** Lets a list hold dialogs with different arguments. */
export function defineDialog<A>(def: DialogDef<A>): DialogDef {
  return def as unknown as DialogDef;
}

export interface OpenDialog {
  key: number;
  id: string;
  args: unknown;
  field?: string;
}

let open: OpenDialog[] = [];
let nextKey = 1;
let onProblem: (message: string) => void = () => {};
const defs = new Map<string, DialogDef>();
const listeners = new Set<() => void>();

function set(next: OpenDialog[]) {
  open = next;
  listeners.forEach((l) => l());
}

/** Adds dialogs, or replaces ones with the same id. */
export function registerDialogs(list: DialogDef[]) {
  list.forEach((d) => defs.set(d.id, d));
}

export const dialogDefs = (): DialogDef[] => [...defs.values()];
export const dialogDef = (id: string): DialogDef | undefined => defs.get(id);
export const isDialogOpen = (id?: string): boolean => (id ? open.some((d) => d.id === id) : open.length > 0);

/** Where to say that a dialog could not open. */
export function onDialogProblem(fn: (message: string) => void) {
  onProblem = fn;
}

/** Opens a dialog, at `field` if given. One that is already open is brought to that field. */
export async function openDialog(id: string, options: { args?: unknown; field?: string } = {}): Promise<boolean> {
  const def = defs.get(id);
  if (!def) {
    onProblem(`There is no "${id}" window`);
    return false;
  }
  try {
    const args = def.prepare ? await def.prepare(options.args as Partial<unknown>) : (options.args ?? {});
    if (args === null) return false;
    set([...open.filter((d) => d.id !== id), { key: nextKey++, id, args, field: options.field }]);
    return true;
  } catch (e) {
    onProblem(e instanceof Error ? e.message : String(e));
    return false;
  }
}

export function closeDialog(id: string) {
  if (open.some((d) => d.id === id)) set(open.filter((d) => d.id !== id));
}

/** Closes a dialog that broke, and says so. */
export function dialogFailed(id: string) {
  closeDialog(id);
  onProblem(`The "${defs.get(id)?.title ?? id}" window stopped working. The log in Help > Diagnostics says why`);
}

/** Waits until a dialog is closed. */
export function dialogClosed(id: string): Promise<void> {
  return new Promise((done) => {
    const look = () => {
      if (isDialogOpen(id)) return;
      listeners.delete(look);
      done();
    };
    listeners.add(look);
    look();
  });
}

export function useOpenDialogs(): OpenDialog[] {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => open,
  );
}
