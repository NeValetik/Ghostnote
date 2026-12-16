import { spawn } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const tauriDir = path.resolve(__dirname, "..", "crates", "tauri-app");
const tauriScript = path.resolve(__dirname, "node_modules", "@tauri-apps", "cli", "tauri.js");
const args = process.argv.slice(2);

const child = spawn(process.execPath, [tauriScript, ...args], {
  cwd: tauriDir,
  stdio: "inherit",
});

child.on("exit", (code) => {
  process.exit(code ?? 0);
});
