import React, { useState } from "react";
import { X } from "lucide-react";
import { listTargets, sameTarget, targetLabel } from "../automation";
import { DialogShell } from "../dialogs/DialogShell";
import type { AutomationTarget, PluginDescriptor, Project } from "../types";
import { controlName, type MidiControls } from "./useMidiControls";
import "./midi.css";

export interface MidiDialogContext {
  project: Project;
  plugins: PluginDescriptor[];
  controls: MidiControls;
}

/** What the knobs of a MIDI controller move, and giving them something to move. */
export const MidiControlsDialog: React.FC<{ ctx: MidiDialogContext; onClose: () => void }> = ({ ctx, onClose }) => {
  const { project, plugins, controls } = ctx;
  const groups = listTargets(project, plugins);
  const [picked, setPicked] = useState(() => JSON.stringify(groups[0].items[0].target));
  const close = () => {
    if (controls.learning) controls.cancel();
    onClose();
  };

  return (
    <DialogShell title="MIDI controls" onClose={close} width={520} hint="Or right-click any knob or fader and choose Learn MIDI control.">
      <div className="midi-learn" data-field="learn">
        <select value={picked} disabled={!!controls.learning} aria-label="What to control" onChange={(e) => setPicked(e.target.value)}>
          {groups.map((g) => (
            <optgroup key={g.title} label={g.title}>
              {g.items.map((it) => (
                <option key={JSON.stringify(it.target)} value={JSON.stringify(it.target)}>
                  {targetLabel(it.target, project, plugins)}
                </option>
              ))}
            </optgroup>
          ))}
        </select>
        {controls.learning ? (
          <button className="gitreq-btn" onClick={controls.cancel}>Cancel</button>
        ) : (
          <button className="gitreq-btn default" onClick={() => controls.learn(JSON.parse(picked) as AutomationTarget)}>Learn</button>
        )}
      </div>
      {controls.learning && (
        <p className="midi-waiting" role="status">
          Move a knob or fader on your controller. If nothing happens, choose the controller in the status bar.
        </p>
      )}
      {controls.list.length === 0 ? (
        <p className="midi-empty">No knob or fader has anything to move yet.</p>
      ) : (
        <ul className="midi-list">
          {controls.list.map((c) => (
            <li key={JSON.stringify(c.target)} className={controls.learning && sameTarget(controls.learning, c.target) ? "learning" : ""}>
              <span className="midi-control">{controlName(c)}</span>
              <span className="midi-target">{targetLabel(c.target, project, plugins)}</span>
              <button className="midi-forget" title="Forget" aria-label={`Forget ${controlName(c)}`} onClick={() => controls.forget(c.target)}>
                <X size={13} />
              </button>
            </li>
          ))}
        </ul>
      )}
    </DialogShell>
  );
};
