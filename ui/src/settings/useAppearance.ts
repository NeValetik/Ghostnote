import { useEffect } from "react";
import { isTauri } from "../bridge";
import { applyAccent } from "./accent";
import { useSetting } from "./settings";

/** Puts the look chosen in Settings on the page. */
export function useAppearance() {
  const corners = useSetting("appearance.corners");
  const motion = useSetting("appearance.motion");
  const zoom = useSetting("appearance.zoom");
  useEffect(() => {
    document.documentElement.dataset.corners = corners;
    document.documentElement.dataset.motion = motion ? "on" : "off";
  }, [corners, motion]);
  const accentId = useSetting("appearance.accent");
  useEffect(applyAccent, [accentId]);
  useEffect(() => {
    if (!isTauri) return;
    void import("@tauri-apps/api/webview")
      .then(({ getCurrentWebview }) => getCurrentWebview().setZoom(zoom / 100))
      // The system's window buttons keep their size, so the room for them must not scale.
      .then(() => document.documentElement.style.setProperty("--zoom", String(zoom / 100)))
      .catch((e) => console.error("Zoom failed:", e));
  }, [zoom]);
}
