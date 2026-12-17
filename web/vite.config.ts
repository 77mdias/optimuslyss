import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  // Tauri serves the build from its own scheme; WebKitGTK >= 2.42 ~ Safari 16.4 (ADR-02).
  build: { target: ["es2022", "safari16.4"] },
  server: { strictPort: true },
  test: { environment: "jsdom", setupFiles: ["src/test/setup.ts"] },
});
