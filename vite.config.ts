import { fileURLToPath, URL } from "node:url";
import process from "node:process";
import { configDefaults, defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [react(), tailwindcss()],

  resolve: {
    alias: {
      "@": fileURLToPath(new URL("./src", import.meta.url)),
    },
  },

  test: {
    // services/ has its own package, tests and tsconfig.
    exclude: [...configDefaults.exclude, "services/**"],
  },

  // CodeMirror loads on first use; listing it here stops the dev server from re-optimizing (and reloading the page) at that moment.
  optimizeDeps: {
    include: [
      "@codemirror/commands",
      "@codemirror/lang-css",
      "@codemirror/lang-html",
      "@codemirror/lang-javascript",
      "@codemirror/lang-json",
      "@codemirror/lang-markdown",
      "@codemirror/lang-php",
      "@codemirror/lang-python",
      "@codemirror/lang-rust",
      "@codemirror/lang-cpp",
      "@codemirror/lang-go",
      "@codemirror/lang-java",
      "@codemirror/lang-sass",
      "@codemirror/lang-sql",
      "@codemirror/lang-vue",
      "@codemirror/lang-xml",
      "@codemirror/lang-yaml",
      "@codemirror/language",
      "@codemirror/legacy-modes/mode/clike",
      "@codemirror/legacy-modes/mode/dockerfile",
      "@codemirror/legacy-modes/mode/javascript",
      "@codemirror/legacy-modes/mode/lua",
      "@codemirror/legacy-modes/mode/ruby",
      "@codemirror/legacy-modes/mode/shell",
      "@codemirror/legacy-modes/mode/toml",
      "@codemirror/merge",
      "@codemirror/search",
      "@codemirror/state",
      "@codemirror/view",
      "@lezer/common",
      "@lezer/highlight",
      "@norbert_bodziony/bloub",
      "@solidjs/web",
      "solid-js",
    ],
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    // Keep the local Vite bind address aligned with tauri.conf.json's devUrl.
    // Node 26 may resolve localhost to IPv6 only, while WebKit can try IPv4 first.
    host: host || "127.0.0.1",
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
