import React from "react";
import ReactDOM from "react-dom/client";
import { App } from "./App";
import "./styles.css";
import "./native.css";
import "./rounded.css";
import "./shell.css";

import { isTauri } from "./bridge";
import { isMac } from "./components/WindowControls";
import { ErrorBoundary } from "./diagnostics/ErrorBoundary";
import { logUnhandledErrors } from "./diagnostics/diagnosticsApi";

/** Desktop app only: no browser context menu, zoom or reload shortcuts. Text fields keep theirs. */
function nativeGuards() {
  window.addEventListener("contextmenu", (e) => {
    if (!(e.target as HTMLElement | null)?.closest("input, textarea")) e.preventDefault();
  });
  window.addEventListener(
    "wheel",
    (e) => {
      if (e.ctrlKey) e.preventDefault();
    },
    { passive: false },
  );
  window.addEventListener("keydown", (e) => {
    const mod = e.ctrlKey || e.metaKey;
    const zoom = mod && ["+", "-", "=", "0"].includes(e.key);
    const reload = e.key === "F5" || (mod && e.key.toLowerCase() === "r");
    if (zoom || (reload && !import.meta.env.DEV)) e.preventDefault();
  });
}
if (isTauri) nativeGuards();
logUnhandledErrors();
// The Mac title bar needs room for the system's window buttons.
if (isTauri && isMac) document.documentElement.dataset.platform = "mac";

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ErrorBoundary name="Ghostnote's window" whole>
      <App />
    </ErrorBoundary>
  </React.StrictMode>
);
