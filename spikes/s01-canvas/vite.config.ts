import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Relative base so the same dist/ loads from Tauri's custom protocol and from file:// in Chrome.
export default defineConfig({
  base: "./",
  plugins: [react()],
});
