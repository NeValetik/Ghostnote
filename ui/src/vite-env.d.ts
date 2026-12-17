/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** Set to "1" for the GitHub Pages build: shows a DEMO chip in the status bar. */
  readonly VITE_DEMO?: string;
  /** "midnight" starts the browser demo on the house song instead of the rock song. */
  readonly VITE_DEMO_SONG?: string;
}
