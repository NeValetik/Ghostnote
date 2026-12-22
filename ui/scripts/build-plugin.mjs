#!/usr/bin/env node
// Builds one of our own VST3 plugins and puts the finished plugin in plugins/vst3, where the app
// finds it. Other DAWs can load the same folder: copy it to the system VST3 folder. Run from ui/:
//
//   npm run build-guitar      Ghostnote Guitar (crates/guitar-vst)
//   npm run build-orchestra   Ghostnote Orchestra (crates/orchestra-vst)
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, readdirSync, renameSync, rmSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const NAMES = { guitar: "Ghostnote Guitar", orchestra: "Ghostnote Orchestra" };
const plugin = process.argv[2];
const NAME = NAMES[plugin];
if (!NAME) {
  console.error(`Usage: build-plugin.mjs <${Object.keys(NAMES).join(" | ")}>`);
  process.exit(2);
}
const root = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");

// Where VST3 hosts look inside a bundle, per system.
const layouts = {
  "win32-x64": ["x86_64-win", `${NAME}.vst3`, `ghostnote_${plugin}.dll`],
  "win32-arm64": ["arm64-win", `${NAME}.vst3`, `ghostnote_${plugin}.dll`],
  "linux-x64": ["x86_64-linux", `${NAME}.so`, `libghostnote_${plugin}.so`],
  "linux-arm64": ["aarch64-linux", `${NAME}.so`, `libghostnote_${plugin}.so`],
};
const layout = layouts[`${process.platform}-${process.arch}`];
if (!layout) {
  console.error(`Building ${NAME} is not set up for ${process.platform}-${process.arch} yet.`);
  process.exit(1);
}
const [folder, file, library] = layout;

const cargo = spawnSync("cargo", ["build", "--release", "-p", `ghostnote-${plugin}`, "--lib"], { cwd: root, stdio: "inherit" });
if (cargo.status !== 0) process.exit(cargo.status ?? 1);

const targetDir = process.env.CARGO_TARGET_DIR ? resolve(root, process.env.CARGO_TARGET_DIR) : join(root, "target");
const dir = join(root, "plugins", "vst3", `${NAME}.vst3`, "Contents", folder);
const dest = join(dir, file);
mkdirSync(dir, { recursive: true });
for (const old of readdirSync(dir).filter((f) => f.endsWith(".old"))) {
  try {
    rmSync(join(dir, old));
  } catch {
    // Still loaded by a running app; a later build cleans it up.
  }
}
try {
  copyFileSync(join(targetDir, "release", library), dest);
} catch (err) {
  if (err.code !== "EBUSY" && err.code !== "EPERM") throw err;
  // Windows won't overwrite a plugin that is loaded, but it can be moved out of the way. The
  // running app keeps the old one until it is restarted.
  renameSync(dest, `${dest}.${Date.now()}.old`);
  copyFileSync(join(targetDir, "release", library), dest);
  console.log("The plugin is in use: restart the app to load the new build.");
}
console.log(`Ready: ${relative(root, join(dir, "..", ".."))}`);
