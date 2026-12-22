import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, resolve } from "node:path";

export const SITE_DIR = resolve(dirname(fileURLToPath(import.meta.url)), "..");
export const ROOT = resolve(SITE_DIR, "..");

export const REPO = "TimurCravtov/Ghostnote";
export const REPO_URL = `https://github.com/${REPO}`;
export const SPONSOR_URL = "https://github.com/sponsors/TimurCravtov";
export const PLUGINS_URL = "https://plugins.ghostnotedaw.com/";
// GitHub Pages says http until its certificate is ready.
export const SITE_URL = (process.env.SITE_URL || "https://ghostnotedaw.com/").replace(/\/?$/, "/").replace(/^http:/, "https:");
export const BASE = process.env.SITE_BASE ?? new URL(SITE_URL).pathname;
export const VERSION = JSON.parse(readFileSync(resolve(ROOT, "ui/package.json"), "utf8")).version;
export const TAGLINE = "Your free, open-source studio for beats, melodies and mixes.";
export const DESCRIPTION =
  "Ghostnote is a free, open-source digital audio workstation: step sequencer, piano roll, playlist and a 16-insert mixer, with VST3, VST2 and DSPF plugin support. Try it in your browser.";

/** Site-absolute path ("/docs/") -> URL under the deploy base. */
export const href = (p = "") => BASE + p.replace(/^\//, "");
/** Absolute URL for canonical and Open Graph tags. */
export const abs = (p = "") => SITE_URL + p.replace(/^\//, "");

export const esc = (s) =>
  String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
