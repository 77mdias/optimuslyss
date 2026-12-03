// Visual check: screenshot of the graph at fit zoom for a ladder step, before any scenario runs.
// Usage: node scripts/shot.mjs <ladder> <out.png>
import { readFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { chromium } from "playwright";

const [ladder = "0", out = "shot.png"] = process.argv.slice(2);
const dist = join(import.meta.dirname, "..", "dist");
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };
const browser = await chromium.launch({ channel: "chrome" });
const page = await browser.newPage({ viewport: { width: 1920, height: 1080 } });
await page.route("http://s01.local/**", async (route) => {
  const path = normalize(new URL(route.request().url()).pathname).replace(/^\/+/, "") || "index.html";
  await route.fulfill({ body: await readFile(join(dist, path)), contentType: types[extname(path)] ?? "" });
});
await page.goto(`http://s01.local/index.html?ladder=${ladder}`);
await page.waitForTimeout(1500);
await page.screenshot({ path: out });
await browser.close();
