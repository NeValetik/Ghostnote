import { defineDialog, type DialogDef } from "../dialogs/dialogStore";
import { RecoveryDialog } from "./RecoveryDialog";
import { recoveryApi, type RecoveredProject, type RecoveryEntry } from "./recoveryApi";

export type { RecoveredProject } from "./recoveryApi";

interface RecoveryArgs {
  entries: RecoveryEntry[];
  /** At startup: stay closed when there is nothing to recover. */
  onlyIfAny?: boolean;
}

export const recoveryDialogs = (onRestored: (result: RecoveredProject) => void): DialogDef[] => [
  defineDialog<RecoveryArgs>({
    id: "recovery",
    title: "Recover unsaved work",
    keywords: "autosave backup crash restore восстановление автосохранение копия сбой",
    fields: [{ id: "copies", label: "Copies of unsaved work", keywords: "копии несохраненное" }],
    prepare: async (args) => {
      const entries = await recoveryApi.list();
      return entries.length === 0 && args?.onlyIfAny ? null : { entries };
    },
    render: ({ args, close }) => <RecoveryDialog entries={args.entries} onRestored={onRestored} close={close} />,
  }),
];
