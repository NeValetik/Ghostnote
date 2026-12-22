#!/usr/bin/env node
// Puts Ghostnote's own plugins (Ghostnote Guitar and whatever else GhostnotePlugins has released)
// into plugins/vst3, where the app finds them. Run from ui/:
//
//   npm run official-plugins                        install and update what plugins/official-plugins.json asks for
//   npm run official-plugins -- list                what is installed and what there is
//   npm run official-plugins -- choose              go through them and pick: update, another version, keep, leave out
//   npm run official-plugins -- update guitar       the newest version, from now on
//   npm run official-plugins -- use guitar 1.0.0    this version, and stay on it
//   npm run official-plugins -- keep guitar         don't touch what is installed
//   npm run official-plugins -- remove guitar       delete it and leave it out
//
// The commands write the choice into plugins/official-plugins.json, which can also be edited by hand:
// "latest", a version such as "1.0.0", "keep" or "off" for each plugin. Those not in it get "latest".
// A plugin that was built here or copied in by hand is only replaced by `update`, `use` or `choose`.
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative, resolve } from "node:path";
import { createInterface } from "node:readline/promises";
import { fileURLToPath } from "node:url";

const REPO = "TimurCravtov/GhostnotePlugins";
const root = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");
const pluginsDir = process.env.GHOSTNOTE_PLUGINS ? resolve(process.env.GHOSTNOTE_PLUGINS) : join(root, "plugins");
const vst3 = join(pluginsDir, "vst3");
const choicesFile = join(pluginsDir, "official-plugins.json");
/** What this script installed, to tell a release from somebody's own build. Not committed. */
const recordFile = join(vst3, "official-plugins.installed.json");

// How the files of a release end, per system.
const ending = {
  "win32-x64": "-windows-x64.zip",
  "darwin-x64": "-macos.zip",
  "darwin-arm64": "-macos.zip",
  "linux-x64": "-linux-x64.tar.gz",
}[`${process.platform}-${process.arch}`];

const VERSION = /^\d+\.\d+\.\d+(-[\w.]+)?$/;
const readJson = (file, otherwise) => (existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : otherwise);
const writeJson = (file, value) => {
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, JSON.stringify(value, null, 2) + "\n");
};

class Problem extends Error {}

// ---- what there is ----

/** Newest first; a pre-release comes before the version it leads to. */
function newer(a, b) {
  const [x, y] = [a, b].map((v) => v.split("-")[0].split(".").map(Number));
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return y[i] - x[i];
  return a.includes("-") - b.includes("-") || b.localeCompare(a, "en", { numeric: true });
}

/** Every plugin with a release: its name and its versions for this system, newest first. */
async function released() {
  const token = process.env.GITHUB_TOKEN ?? process.env.GH_TOKEN;
  const headers = { accept: "application/vnd.github+json", "user-agent": "ghostnote", ...(token && { authorization: `Bearer ${token}` }) };
  const all = [];
  for (let page = 1; ; page++) {
    const res = await fetch(`https://api.github.com/repos/${REPO}/releases?per_page=100&page=${page}`, { headers }).catch((e) => {
      throw new Problem(`Could not reach GitHub (${e.cause?.code ?? e.message}). Nothing was changed.`);
    });
    if (res.status === 403 || res.status === 429) throw new Problem("GitHub wants a break: too many requests. Try again in an hour, or set GITHUB_TOKEN.");
    if (!res.ok) throw new Problem(`GitHub answered ${res.status}. Nothing was changed.`);
    const some = await res.json();
    all.push(...some);
    if (some.length < 100) break;
  }
  const plugins = new Map();
  for (const r of all) {
    // Tags are like guitar-v1.1.0, files like Ghostnote-Guitar-1.1.0-windows-x64.zip.
    const [, slug, version] = r.tag_name.match(/^([a-z0-9-]+)-v(.+)$/) ?? [];
    const file = r.assets.find((a) => a.name.endsWith(`-${version}${ending}`));
    if (r.draft || !slug || !VERSION.test(version) || !file) continue;
    const name = file.name.slice(0, -`-${version}${ending}`.length).replaceAll("-", " ");
    const p = plugins.get(slug) ?? { slug, name, versions: [] };
    p.versions.push({ version, early: r.prerelease || version.includes("-"), url: file.browser_download_url, digest: file.digest });
    plugins.set(slug, p);
  }
  for (const p of plugins.values()) {
    p.versions.sort((a, b) => newer(a.version, b.version));
    p.latest = (p.versions.find((v) => !v.early) ?? p.versions[0]).version;
  }
  return [...plugins.values()].sort((a, b) => a.name.localeCompare(b.name));
}

// ---- what is installed ----

const leftover = (f) => f.endsWith(".old") || f.endsWith(".new");
const files = (dir) =>
  readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((f) => f.isFile())
    .map((f) => relative(dir, join(f.parentPath, f.name)).replaceAll("\\", "/"))
    .sort();

function fingerprint(dir) {
  const hash = createHash("sha256");
  for (const f of files(dir).filter((f) => !leftover(f))) hash.update(`${f}\0`).update(readFileSync(join(dir, f)));
  return hash.digest("hex");
}

const bundle = (p) => join(vst3, `${p.name}.vst3`);

/** The installed version, "own build" if it isn't one of ours, or undefined. */
function installed(p) {
  if (!existsSync(bundle(p))) return undefined;
  const known = readJson(recordFile, {})[p.slug];
  return known?.fingerprint === fingerprint(bundle(p)) ? known.version : OWN;
}
const OWN = "own build";

// ---- installing ----

function unpack(archive, dest) {
  // Windows' own tar reads ZIP files; Git Bash would find its GNU tar first, which can't.
  const system = join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe");
  const tar = process.platform === "win32" && existsSync(system) ? system : "tar";
  if (spawnSync(tar, ["-xf", archive, "-C", dest], { stdio: "pipe" }).status === 0) return;
  if (archive.endsWith(".zip") && spawnSync("unzip", ["-q", "-o", archive, "-d", dest], { stdio: "pipe" }).status === 0) return;
  throw new Problem("the download could not be unpacked");
}

/** Makes `to` the same as `from`. Returns whether a running app still uses the old one. */
function replace(from, to) {
  let inUse = false;
  const wanted = files(from);
  // Everything is on this disk before the first file is exchanged.
  for (const f of wanted) {
    mkdirSync(dirname(join(to, f)), { recursive: true });
    copyFileSync(join(from, f), join(to, `${f}.new`));
  }
  for (const f of wanted) {
    const dest = join(to, f);
    try {
      renameSync(`${dest}.new`, dest);
    } catch (e) {
      if (!["EBUSY", "EPERM", "EACCES"].includes(e.code)) throw e;
      // Windows won't overwrite a plugin that is loaded, but it can be moved out of the way.
      renameSync(dest, `${dest}.${Date.now()}.old`);
      renameSync(`${dest}.new`, dest);
      inUse = true;
    }
  }
  for (const f of files(to).filter((f) => !wanted.includes(f))) {
    try {
      rmSync(join(to, f));
    } catch {
      // Still loaded; the next update cleans it up.
      inUse = true;
    }
  }
  return inUse;
}

async function install(p, version) {
  const release = p.versions.find((v) => v.version === version);
  if (!release) throw new Problem(`there is no version ${version} for this system. There is: ${p.versions.map((v) => v.version).join(", ")}`);
  if (!release.digest?.startsWith("sha256:")) throw new Problem("GitHub has no checksum for this file, so it can't be trusted");
  const work = mkdtempSync(join(tmpdir(), "ghostnote-plugin-"));
  try {
    const res = await fetch(release.url);
    if (!res.ok) throw new Problem(`the download failed (HTTP ${res.status})`);
    const bytes = Buffer.from(await res.arrayBuffer());
    const got = `sha256:${createHash("sha256").update(bytes).digest("hex")}`;
    if (got !== release.digest) throw new Problem("the download doesn't match its checksum, so it was thrown away");
    const archive = join(work, `download${ending.slice(ending.indexOf("."))}`);
    writeFileSync(archive, bytes);
    const unpacked = join(work, "unpacked");
    mkdirSync(unpacked);
    unpack(archive, unpacked);
    // On Linux it is in a folder, next to an installer.
    const source = [unpacked, ...readdirSync(unpacked).map((d) => join(unpacked, d))].map((d) => join(d, `${p.name}.vst3`)).find(existsSync);
    if (!source) throw new Problem(`${p.name}.vst3 is not in the download`);
    const print = fingerprint(source);
    const inUse = replace(source, bundle(p));
    writeJson(recordFile, { ...readJson(recordFile, {}), [p.slug]: { version, fingerprint: print } });
    return inUse;
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

function remove(p) {
  try {
    rmSync(bundle(p), { recursive: true, force: true });
  } catch (e) {
    if (!["EBUSY", "EPERM", "EACCES"].includes(e.code)) throw e;
    throw new Problem("it is in use. Close Ghostnote and try again");
  }
  const { [p.slug]: _, ...rest } = readJson(recordFile, {});
  writeJson(recordFile, rest);
}

// ---- choices ----

const choices = () => readJson(choicesFile, {});
const choice = (p) => choices()[p.slug] ?? "latest";
const choose = (p, value) => writeJson(choicesFile, { ...choices(), [p.slug]: value });

/** Brings a plugin to what is chosen for it. `replaceOwn`: also if it isn't one of our releases. */
async function apply(p, replaceOwn) {
  const [want, have] = [choice(p), installed(p)];
  const say = (text) => console.log(`${p.name}: ${text}`);
  if (want === "keep") return say(have ? `kept as it is (${have})` : "not installed, and set to keep");
  if (want === "off") return say(have ? `left out, but ${have} is still installed; \`remove ${p.slug}\` deletes it` : "left out");
  if (want !== "latest" && !VERSION.test(want)) throw new Problem(`"${want}" in ${relative(root, choicesFile)} should be "latest", "keep", "off" or a version like ${p.latest}`);
  const version = want === "latest" ? p.latest : want;
  if (have === version) return say(`${version} is installed${want === "latest" ? " and up to date" : ""}`);
  if (have === OWN && !replaceOwn) return say(`left alone, because it is your own build. \`update ${p.slug}\` replaces it with ${version}`);
  const inUse = await install(p, version);
  say(`${have ? `${have} → ${version}` : `${version} installed`}${inUse ? ". Restart Ghostnote to load it" : ""}`);
}

function table(plugins) {
  const rows = plugins.map((p) => [p.name, p.slug, installed(p) ?? "-", choice(p), p.versions.map((v) => v.version).join(", ")]);
  const all = [["Plugin", "Short name", "Installed", "Chosen", "Available"], ...rows];
  const width = all[0].map((_, i) => Math.max(...all.map((r) => r[i].length)));
  for (const r of all) console.log(r.map((c, i) => c.padEnd(width[i])).join("   ").trimEnd());
}

async function menu(plugins) {
  if (!process.stdin.isTTY) throw new Problem("`choose` asks questions, so it needs a terminal. `update`, `use` and `keep` don't.");
  const input = createInterface({ input: process.stdin, output: process.stdout });
  try {
    for (const p of plugins) {
      const have = installed(p);
      console.log(`\n${p.name}: ${have ? `${have} installed` : "not installed"}, newest is ${p.latest}, chosen: ${choice(p)}`);
      const own = have === OWN ? " (replaces your own build)" : "";
      console.log(`  u  always the newest${own}\n  v  pick a version${own}\n  k  keep what is there\n  r  remove and leave out${have === OWN ? " (deletes your own build)" : ""}`);
      const answer = (await input.question("  Enter changes nothing: ")).trim().toLowerCase();
      if (answer === "u") choose(p, "latest");
      else if (answer === "k") choose(p, "keep");
      else if (answer === "r") {
        remove(p);
        choose(p, "off");
      } else if (answer === "v") {
        const version = (await input.question(`  Which one? ${p.versions.map((v) => v.version).join(", ")}: `)).trim();
        if (!p.versions.some((v) => v.version === version)) {
          console.log("  There is no such version, so nothing was changed.");
          continue;
        }
        choose(p, version);
      } else {
        if (answer) console.log("  That is none of them, so nothing was changed.");
        continue;
      }
      await apply(p, true);
    }
  } finally {
    input.close();
  }
}

// ---- commands ----

async function main() {
  const [command = "install", slug, version, ...more] = process.argv.slice(2);
  const usage = "Commands: list, choose, update <plugin>, use <plugin> <version>, keep <plugin>, remove <plugin>";
  const takes = { install: 0, list: 0, choose: 0, update: 1, use: 2, keep: 1, remove: 1 }[command];
  if (takes === undefined || more.length || [slug, version].filter(Boolean).length > takes) throw new Problem(usage);
  if (!ending) throw new Problem(`There are no official plugins for ${process.platform}-${process.arch} yet.`);

  const plugins = await released();
  const one = () => {
    const p = plugins.find((p) => p.slug === slug?.toLowerCase());
    if (!p) throw new Problem(`${slug ? `No release of "${slug}".` : "Which plugin?"} There is: ${plugins.map((p) => p.slug).join(", ")}`);
    return p;
  };
  switch (command) {
    case "list":
      return table(plugins);
    case "choose":
      return menu(plugins);
    case "keep":
      choose(one(), "keep");
      return apply(one());
    case "use": {
      const p = one();
      if (!p.versions.some((v) => v.version === version)) throw new Problem(`${p.name} has these versions: ${p.versions.map((v) => v.version).join(", ")}`);
      choose(p, version);
      return apply(p, true);
    }
    case "remove": {
      const p = one();
      remove(p);
      choose(p, "off");
      return console.log(`${p.name}: removed`);
    }
    case "update": {
      const p = one();
      choose(p, "latest");
      return apply(p, true);
    }
  }
  // Everything as chosen. One that fails doesn't stop the others.
  let failed = false;
  for (const p of plugins) {
    try {
      await apply(p, false);
    } catch (e) {
      if (!(e instanceof Problem)) throw e;
      console.error(`${p.name}: ${e.message}`);
      failed = true;
    }
  }
  if (failed) process.exitCode = 1;
}

main().catch((e) => {
  console.error(e instanceof Problem ? e.message : e);
  process.exitCode = 1;
});
