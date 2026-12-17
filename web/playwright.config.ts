import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { defineConfig } from "@playwright/test";

/**
 * E2E against the real core (`pnpm e2e`, not in CI yet). Needs a debug `oly-server` binary:
 *   cargo build -p oly-server && OLY_SERVER_BIN=target/debug/oly-server pnpm e2e
 * The server runs with the offline fake provider (`OLY_FAKE_PROVIDER=1`) on a fresh data
 * directory; the UI is the Vite dev server, which proxies /rpc to it.
 */
const server = process.env.OLY_SERVER_BIN ?? "../target/debug/oly-server";
const dataDir = mkdtempSync(join(tmpdir(), "oly-e2e-"));

export default defineConfig({
  testDir: "e2e",
  timeout: 60_000,
  workers: 1,
  reporter: "list",
  use: {
    baseURL: "http://localhost:5173",
    locale: "pt-BR",
    // The system Chrome, so no browser download is needed; set PW_CHANNEL="" for Playwright's Chromium.
    channel: process.env.PW_CHANNEL ?? "chrome",
    trace: "retain-on-failure",
  },
  webServer: [
    {
      command: server,
      // /rpc only speaks WebSocket, so readiness is the port accepting connections.
      port: 7878,
      reuseExistingServer: false,
      env: { OLY_FAKE_PROVIDER: "1", OLY_DATA_DIR: dataDir },
      stdout: "pipe",
      timeout: 60_000,
    },
    { command: "pnpm dev --port 5173", url: "http://localhost:5173", reuseExistingServer: false, timeout: 60_000 },
  ],
});
