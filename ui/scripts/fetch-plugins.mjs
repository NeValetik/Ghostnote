#!/usr/bin/env node
// Downloads the open-source plugins listed in plugins/default-plugins.json into
// plugins/vst3 and plugins/vst2. Each download is checked against its pinned sha256
// before anything is unpacked. Run from ui/: `npm run fetch-plugins` (add `--force`
// to reinstall plugins that are already there).
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");
const pluginsDir = join(root, "plugins");
const manifest = JSON.parse(readFileSync(join(pluginsDir, "default-plugins.json"), "utf8"));
const force = process.argv.includes("--force");
const platform = `${process.platform}-${process.arch}`;

const unzip = (zip, dest) => {
  // bsdtar (Windows 10+, macOS) reads zip files; fall back to unzip elsewhere.
  const tar = spawnSync("tar", ["-xf", zip, "-C", dest], { stdio: "pipe" });
  if (tar.status === 0) return;
  const uz = spawnSync("unzip", ["-q", "-o", zip, "-d", dest], { stdio: "pipe" });
  if (uz.status !== 0) throw new Error(`could not unpack ${basename(zip)}`);
};

const wanted = manifest.plugins.filter((p) => p.platform === platform);
if (wanted.length === 0) {
  console.log(`No default plugin builds are listed for ${platform} yet.`);
  process.exit(0);
}

const installed = [];
let failures = 0;
for (const p of wanted) {
  const target = join(pluginsDir, p.format, basename(p.extract));
  if (existsSync(target) && !force) {
    console.log(`✓ ${p.name} already installed`);
    installed.push(p);
    continue;
  }
  const work = mkdtempSync(join(tmpdir(), "depeche-plugin-"));
  try {
    process.stdout.write(`↓ ${p.name} ${p.version} … `);
    const res = await fetch(p.url);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const bytes = Buffer.from(await res.arrayBuffer());
    const sha = createHash("sha256").update(bytes).digest("hex");
    if (sha !== p.sha256) {
      throw new Error(`checksum mismatch (got ${sha}); the release may have changed — update default-plugins.json`);
    }
    const zip = join(work, "download.zip");
    writeFileSync(zip, bytes);
    const unpacked = join(work, "unpacked");
    mkdirSync(unpacked);
    unzip(zip, unpacked);
    const src = join(unpacked, p.extract);
    if (!existsSync(src)) throw new Error(`${p.extract} not found in the archive`);
    mkdirSync(dirname(target), { recursive: true });
    rmSync(target, { recursive: true, force: true });
    cpSync(src, target, { recursive: true });
    console.log(`ok (${(bytes.length / 1e6).toFixed(1)} MB)`);
    installed.push(p);
  } catch (err) {
    console.log(`failed: ${err.message}`);
    failures++;
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

// Licenses travel with the binaries: say what each one is and where its source lives.
const notice = [
  "# Third-party plugins",
  "",
  "Installed by `npm run fetch-plugins` from each project's official release. These are separate",
  "programs under their own licenses; Depeche Studio only loads them. Source code is available at",
  "the links below.",
  "",
  "| Plugin | Format | Version | License | Source |",
  "| --- | --- | --- | --- | --- |",
  ...installed.map((p) => `| ${p.name} (${p.kind}) | ${p.format.toUpperCase()} | ${p.version} | ${p.license} | ${p.source} |`),
  "",
].join("\n");
for (const fmt of new Set(installed.map((p) => p.format))) {
  writeFileSync(join(pluginsDir, fmt, "THIRD-PARTY-PLUGINS.md"), notice);
}

console.log(`\n${installed.length} of ${wanted.length} plugins ready in plugins/vst3 and plugins/vst2.`);
if (failures) process.exit(1);
