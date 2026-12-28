import react from "@vitejs/plugin-react";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import type { Plugin } from "vite";
import { defineConfig } from "vitest/config";

const src = resolve(dirname(fileURLToPath(import.meta.url)), "src");

/** Gives every import of src/bridge.ts the demo's stand-in instead. */
const demoBridge: Plugin = {
  name: "demo-bridge",
  enforce: "pre",
  resolveId(source, importer) {
    if (!importer || !source.endsWith("/bridge")) return;
    if (resolve(dirname(importer), `${source}.ts`) === resolve(src, "bridge.ts")) {
      return resolve(src, "demo/bridge.ts");
    }
  },
};

export default defineConfig(({ mode }) => ({
  plugins: [react(), mode === "demo" && demoBridge],
  // GitHub Pages serves the demo under the repository's name.
  base: mode === "demo" ? "/Git-Graph/" : "/",
  // Keep Rust errors on screen, and give Tauri the fixed port it expects.
  clearScreen: false,
  // Keep every font a file: the app's security policy refuses `data:` fonts.
  build: { assetsInlineLimit: 0, outDir: mode === "demo" ? "dist-demo" : "dist" },
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**", "**/target/**"] },
  },
  test: {
    environment: "jsdom",
    setupFiles: "./src/test-setup.ts",
  },
}));
