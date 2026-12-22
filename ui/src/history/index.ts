import { useSyncExternalStore } from "react";
import { dawBridge } from "../bridge";
import { getSetting } from "../settings/settings";
import { EditHistory, type HistorySnapshot } from "./EditHistory";

/** A button of the mouse is down, so a drag may be going on. */
let pressed = false;
window.addEventListener("pointerdown", () => (pressed = true), true);
["pointerup", "pointercancel", "blur"].forEach((e) => window.addEventListener(e, () => (pressed = false), true));

export const editHistory = new EditHistory(
  (project) => dawBridge.applyProject(project),
  () => getSetting("history.limit"),
  () => pressed,
);

export function useEditHistory(): HistorySnapshot {
  return useSyncExternalStore(editHistory.subscribe, editHistory.snapshot);
}
