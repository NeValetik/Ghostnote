/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** Set to "1" for the GitHub Pages build: shows a DEMO chip in the status bar. */
  readonly VITE_DEMO?: string;
  /** "rock" starts the browser demo on the rock song. */
  readonly VITE_DEMO_SONG?: string;
}
