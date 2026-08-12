import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// Dev: Vite serves the SPA on :5173 and proxies API/media calls to the
// FastAPI loopback service on :8000. In production, FastAPI serves the built
// SPA same-origin, so no proxy is needed.
const API = "http://127.0.0.1:8000";

export default defineConfig({
  plugins: [react()],
  server: {
    proxy: {
      "/runs": API,
      "/undo": API,
      "/history": API,
      "/media": API,
      "/health": API,
    },
  },
});
