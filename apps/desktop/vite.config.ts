import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { loadEnv } from "vite";
import { defineConfig } from "vitest/config";

// Tauri expects a fixed dev-server port and must not be hidden behind Vite's screen clearing.
export default defineConfig(({ mode }) => {
  // `tauri android dev` on a real phone sets this to the computer's LAN address, so the phone can
  // load the UI (and hot reload) from the dev server.
  const host = loadEnv(mode, ".", "TAURI_DEV_HOST").TAURI_DEV_HOST;
  return {
    plugins: [react(), tailwindcss()],
    clearScreen: false,
    server: {
      port: 1420,
      strictPort: true,
      host: host || false,
      hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
      watch: { ignored: ["**/src-tauri/**"] },
    },
    envPrefix: ["VITE_", "TAURI_ENV_"],
    build: { target: "es2022", sourcemap: false },
    test: { environment: "node" },
  };
});
