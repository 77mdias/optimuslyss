// Runs dist/ in headed Google Chrome (Blink, the engine inside WebView2) and writes the result JSON.
// Usage: node scripts/chrome.mjs <out.json> <query string>
import { readFile, writeFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { chromium } from "playwright";

const [out, query = ""] = process.argv.slice(2);
if (!out) throw new Error("usage: chrome.mjs <out.json> [query]");
const dist = join(import.meta.dirname, "..", "dist");
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };

const browser = await chromium.launch({
  channel: "chrome",
  headless: false,
  args: ["--ozone-platform=wayland"],
});
try {
  const page = await browser.newPage({ viewport: null });
  // --start-fullscreen is ignored under Wayland; ask through CDP so both engines get 1920x1080.
  const cdp = await page.context().newCDPSession(page);
  const { windowId } = await cdp.send("Browser.getWindowForTarget");
  await cdp.send("Browser.setWindowBounds", { windowId, bounds: { windowState: "fullscreen" } });
  await new Promise((r) => setTimeout(r, 1000));
  // Serve dist/ on a fake origin: module scripts do not load from file://.
  await page.route("http://s01.local/**", async (route) => {
    const path = normalize(new URL(route.request().url()).pathname).replace(/^\/+/, "") || "index.html";
    const body = await readFile(join(dist, path));
    await route.fulfill({ body, contentType: types[extname(path)] ?? "application/octet-stream" });
  });
  await page.goto(`http://s01.local/index.html?${query}`);
  const handle = await page.waitForFunction(() => window.__s01Result, null, { timeout: 180_000, polling: 1000 });
  await writeFile(out, JSON.stringify(await handle.jsonValue()));
} finally {
  await browser.close();
}
