import React, { useEffect, useRef } from "react";
import { ErrorBoundary } from "../diagnostics/ErrorBoundary";
import { closeDialog, dialogDef, dialogFailed, registerDialogs, useOpenDialogs, type DialogDef, type OpenDialog } from "./dialogStore";

/** Scrolls to the field, marks it for a moment and puts the cursor in it. */
function revealField(root: HTMLElement, field: string): boolean {
  const el = root.querySelector<HTMLElement>(`[data-field="${CSS.escape(field)}"]`);
  if (!el) return false;
  el.scrollIntoView({ block: "center" });
  el.classList.add("field-revealed");
  window.setTimeout(() => el.classList.remove("field-revealed"), 1800);
  const control = "input, select, textarea, button, [tabindex]";
  (el.matches(control) ? el : el.querySelector<HTMLElement>(control))?.focus({ preventScroll: true });
  return true;
}

const Mounted: React.FC<{ dialog: OpenDialog; def: DialogDef }> = ({ dialog, def }) => {
  const ref = useRef<HTMLDivElement>(null);
  const field = dialog.field;

  useEffect(() => {
    const root = ref.current;
    if (!field || !root || revealField(root, field)) return;
    // Some dialogs load their content first.
    const watch = new MutationObserver(() => revealField(root, field) && watch.disconnect());
    watch.observe(root, { childList: true, subtree: true });
    const stop = window.setTimeout(() => watch.disconnect(), 3000);
    return () => {
      watch.disconnect();
      window.clearTimeout(stop);
    };
  }, [field]);

  return (
    <div className="dialog-slot" ref={ref} data-dialog={dialog.id}>
      {def.render({ args: dialog.args, close: () => closeDialog(dialog.id) })}
    </div>
  );
};

/** Renders the open dialogs. `dialogs` are the ones known here; other modules may register more. */
export const DialogHost: React.FC<{ dialogs: DialogDef[] }> = ({ dialogs }) => {
  registerDialogs(dialogs);
  return (
    <>
      {useOpenDialogs().map((d) => {
        const def = dialogDef(d.id);
        return (
          def && (
            <ErrorBoundary key={d.key} name={def.title} onFail={() => dialogFailed(d.id)}>
              <Mounted dialog={d} def={def} />
            </ErrorBoundary>
          )
        );
      })}
    </>
  );
};
