#!/usr/bin/env node
// Writes the body of a GitHub release to stdout.
//
//   node scripts/release-notes.mjs v1.0.0
//
// It is the release banner, the version's section of CHANGELOG.md and a note on installing.
// release.yml appends GitHub's generated "What's changed" list after it.
// GITHUB_REPOSITORY (owner/name) says where the banner is served from.

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const tag = process.argv[2];
if (!tag) {
  console.error("Usage: release-notes.mjs vX.Y.Z");
  process.exit(1);
}
const version = tag.replace(/^v/, "");
const repo = process.env.GITHUB_REPOSITORY || "TimurCravtov/Ghostnote";

/** The text under "## [version]" in the changelog, up to the next version heading. */
function changelogSection(v) {
  const lines = fs.readFileSync(path.join(root, "CHANGELOG.md"), "utf8").replace(/\r\n/g, "\n").split("\n");
  const start = lines.findIndex((l) => l.startsWith(`## [${v}]`));
  if (start < 0) return "";
  let end = lines.findIndex((l, i) => i > start && l.startsWith("## ["));
  if (end < 0) end = lines.length;
  return lines.slice(start + 1, end).join("\n").trim();
}

const body = changelogSection(version);
const out = [
  `<p align="center"><img src="https://raw.githubusercontent.com/${repo}/${tag}/docs/assets/banner.png" alt="Ghostnote ${version}" width="900"></p>`,
  "",
  body || `Ghostnote ${version}.`,
  "",
  "## Install",
  "",
  "Download the installer for your system below: `.msi` or `-setup.exe` for Windows, `.dmg` for macOS (Apple Silicon and Intel), `.deb`, `.rpm` or `.AppImage` for Linux.",
  "",
  "The installers are not code-signed yet, so Windows SmartScreen and macOS Gatekeeper warn the first time you open Ghostnote.",
  "",
];
process.stdout.write(out.join("\n"));
