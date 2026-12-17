import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// GHOSTNOTE_BASE lets the GitHub Pages build run from a sub-path (e.g. "/Ghostnote/").
export default defineConfig({
  base: process.env.GHOSTNOTE_BASE ?? "/",
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    // The About window shows CHANGELOG.md from the repository root.
    fs: { allow: [".."] },
    watch: {
      ignored: ["**/target/**"],
    },
  },
});
