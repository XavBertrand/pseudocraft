/// <reference types="vitest/config" />
import { fileURLToPath } from "node:url";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig, searchForWorkspaceRoot } from "vite";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  // theme.test.ts reads the stylesheets; Vitest empties CSS imports otherwise.
  test: { css: { include: [/\.css\?raw$/] } },
  server: {
    host: "localhost",
    port: 1420,
    strictPort: true,
    fs: {
      allow: [searchForWorkspaceRoot(process.cwd()), fileURLToPath(new URL("../../tests/fixtures", import.meta.url))],
    },
  },
});
