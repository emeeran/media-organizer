import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// The app is a Tauri 2 SPA — the Rust backend is in-process (commands +
// events), so there is no API server and no dev proxy. Dev server runs on a
// fixed port matching tauri.conf.json's devUrl.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
  },
});
