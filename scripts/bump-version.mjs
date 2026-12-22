#!/usr/bin/env node
// Keeps the app version in one place's worth of effort.
//
//   node scripts/bump-version.mjs patch|minor|major   bump from the current version
//   node scripts/bump-version.mjs 1.2.3[-rc.1]        set an exact version
//   node scripts/bump-version.mjs --current           print the current version
//   node scripts/bump-version.mjs --check [v1.2.3]    fail unless every file agrees
//                                                      (and equals the given version)
//
// Files kept in sync: Cargo.toml ([workspace.package]), Cargo.lock (workspace crates),
// ui/package.json, ui/package-lock.json, crates/tauri-app/tauri.conf.json,
// site/package.json, site/package-lock.json and the version badge in README.md.

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const file = (...p) => path.join(root, ...p);
const read = (...p) => fs.readFileSync(file(...p), "utf8");
const write = (p, s) => fs.writeFileSync(file(...p), s);

/** The shields.io badge at the top of the README; a dash inside a version is written as two. */
const BADGE = /img\.shields\.io\/badge\/version-(.+?)-9b78fc/;

const SEMVER = /^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?$/;

/** Names of the crates in this workspace, to find their entries in Cargo.lock. */
function workspaceCrateNames() {
  const dir = file("crates");
  return fs
    .readdirSync(dir)
    .map((d) => path.join(dir, d, "Cargo.toml"))
    .filter((p) => fs.existsSync(p))
    .map((p) => /^name\s*=\s*"([^"]+)"/m.exec(fs.readFileSync(p, "utf8"))?.[1])
    .filter(Boolean);
}

function readVersions() {
  const cargo = /\[workspace\.package\][^[]*?\nversion\s*=\s*"([^"]+)"/.exec(read("Cargo.toml"))?.[1];
  const pkg = JSON.parse(read("ui", "package.json")).version;
  const lock = JSON.parse(read("ui", "package-lock.json"));
  const tauri = JSON.parse(read("crates", "tauri-app", "tauri.conf.json")).version;
  const site = JSON.parse(read("site", "package.json")).version;
  const siteLock = JSON.parse(read("site", "package-lock.json"));
  const badge = BADGE.exec(read("README.md"))?.[1]?.replace(/--/g, "-");
  const cargoLock = read("Cargo.lock");
  const crates = Object.fromEntries(
    workspaceCrateNames().map((n) => [
      n,
      new RegExp(`name = "${n}"\\r?\\nversion = "([^"]+)"`).exec(cargoLock)?.[1],
    ])
  );
  return {
    "Cargo.toml": cargo,
    "ui/package.json": pkg,
    "ui/package-lock.json": lock.version,
    "ui/package-lock.json (root package)": lock.packages?.[""]?.version,
    "crates/tauri-app/tauri.conf.json": tauri,
    "site/package.json": site,
    "site/package-lock.json": siteLock.version,
    "site/package-lock.json (root package)": siteLock.packages?.[""]?.version,
    "README.md (version badge)": badge,
    ...Object.fromEntries(Object.entries(crates).map(([n, v]) => [`Cargo.lock (${n})`, v])),
  };
}

function current() {
  const v = readVersions();
  const distinct = [...new Set(Object.values(v))];
  if (distinct.length !== 1 || !distinct[0]) {
    const lines = Object.entries(v).map(([k, x]) => `  ${k}: ${x ?? "(missing)"}`);
    throw new Error(`Versions disagree:\n${lines.join("\n")}`);
  }
  return distinct[0];
}

function next(from, kind) {
  const m = SEMVER.exec(from);
  if (!m) throw new Error(`Current version "${from}" is not semver`);
  const [maj, min, pat] = [Number(m[1]), Number(m[2]), Number(m[3])];
  if (kind === "major") return `${maj + 1}.0.0`;
  if (kind === "minor") return `${maj}.${min + 1}.0`;
  // A pre-release patches to its own release (1.2.3-rc.1 -> 1.2.3).
  return m[4] ? `${maj}.${min}.${pat}` : `${maj}.${min}.${pat + 1}`;
}

function replaceOnce(text, re, replacement, label) {
  if (!re.test(text)) throw new Error(`Could not find the version in ${label}`);
  return text.replace(re, replacement);
}

function apply(version) {
  write(["Cargo.toml"], replaceOnce(
    read("Cargo.toml"),
    /(\[workspace\.package\][^[]*?\nversion\s*=\s*")[^"]+(")/,
    `$1${version}$2`,
    "Cargo.toml"
  ));

  let lock = read("Cargo.lock");
  for (const n of workspaceCrateNames()) {
    lock = replaceOnce(lock, new RegExp(`(name = "${n}"\\r?\\nversion = ")[^"]+(")`), `$1${version}$2`, `Cargo.lock (${n})`);
  }
  write(["Cargo.lock"], lock);

  const pkg = JSON.parse(read("ui", "package.json"));
  pkg.version = version;
  write(["ui", "package.json"], JSON.stringify(pkg, null, 2) + "\n");

  const pl = JSON.parse(read("ui", "package-lock.json"));
  pl.version = version;
  if (pl.packages?.[""]) pl.packages[""].version = version;
  write(["ui", "package-lock.json"], JSON.stringify(pl, null, 2) + "\n");

  const tauri = JSON.parse(read("crates", "tauri-app", "tauri.conf.json"));
  tauri.version = version;
  write(["crates", "tauri-app", "tauri.conf.json"], JSON.stringify(tauri, null, 2) + "\n");

  const site = JSON.parse(read("site", "package.json"));
  site.version = version;
  write(["site", "package.json"], JSON.stringify(site, null, 2) + "\n");

  const sl = JSON.parse(read("site", "package-lock.json"));
  sl.version = version;
  if (sl.packages?.[""]) sl.packages[""].version = version;
  write(["site", "package-lock.json"], JSON.stringify(sl, null, 2) + "\n");

  write(["README.md"], replaceOnce(
    read("README.md"),
    /(img\.shields\.io\/badge\/version-).+?(-9b78fc)/,
    `$1${version.replace(/-/g, "--")}$2`,
    "README.md"
  ));
}

const [arg, extra] = process.argv.slice(2);
try {
  if (!arg) throw new Error("Usage: bump-version.mjs patch|minor|major|<x.y.z> | --current | --check [vX.Y.Z]");
  if (arg === "--current") {
    console.log(current());
  } else if (arg === "--check") {
    const v = current();
    if (extra && extra.replace(/^v/, "") !== v) {
      throw new Error(`Tag ${extra} does not match the version in the repository (${v}). Bump it with a release PR first.`);
    }
    console.log(`ok: ${v}`);
  } else {
    const from = current();
    const to = ["patch", "minor", "major"].includes(arg) ? next(from, arg) : arg.replace(/^v/, "");
    if (!SEMVER.test(to)) throw new Error(`"${to}" is not a valid version (expected x.y.z or x.y.z-pre)`);
    if (to === from) throw new Error(`Already at ${from}`);
    apply(to);
    console.log(`${from} -> ${to}`);
  }
} catch (e) {
  console.error(`error: ${e.message}`);
  process.exit(1);
}
