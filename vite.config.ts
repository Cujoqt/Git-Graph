import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],
  // Keep Rust errors on screen, and give Tauri the fixed port it expects.
  clearScreen: false,
  // Keep every font a file: the app's security policy refuses `data:` fonts.
  build: { assetsInlineLimit: 0 },
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**", "**/target/**"] },
  },
  test: {
    environment: "jsdom",
    setupFiles: "./src/test-setup.ts",
  },
});
