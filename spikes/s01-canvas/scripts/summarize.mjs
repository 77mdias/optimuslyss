// Prints a markdown table from results/*.json: median across repetitions, plus the worst repetition.
// Usage: node scripts/summarize.mjs <results dir>
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const dir = process.argv[2] ?? "results";
const groups = new Map();
for (const f of readdirSync(dir).filter((f) => f.endsWith(".json")).sort()) {
  const m = f.match(/^(\w+)-ladder(\d)-cpu([\w-]+)-\d+\.json$/);
  if (!m) continue;
  const r = JSON.parse(readFileSync(join(dir, f), "utf8"));
  if (r.error) throw new Error(`${f}: ${r.error}`);
  const s = r.sanity;
  if (!s.panMoved || !s.nodeMoved || s.zoomRange[1] < 1.4) throw new Error(`${f}: synthetic input did not move the canvas`);
  const key = `${m[1]}|${m[2]}|${m[3]}`;
  if (!groups.has(key)) groups.set(key, []);
  groups.get(key).push(r);
}

const median = (xs) => {
  const s = [...xs].sort((a, b) => a - b);
  const n = s.length;
  return n % 2 ? s[(n - 1) / 2] : (s[n / 2 - 1] + s[n / 2]) / 2;
};
const fmt = (x) => (Math.round(x * 10) / 10).toFixed(1);

console.log("| motor | degrau | CPUs | cenário | p50 fps (mediana / pior) | p95 ms (mediana / pior) | % quadros > 20 ms | reps |");
console.log("|---|---|---|---|---|---|---|---|");
for (const [key, runs] of groups) {
  const [engine, ladder, cpu] = key.split("|");
  for (const sc of ["pan", "zoom", "drag"]) {
    const p50 = runs.map((r) => r.scenarios[sc].p50Fps);
    const p95 = runs.map((r) => r.scenarios[sc].p95Ms);
    const over = runs.map((r) => r.scenarios[sc].over20msPct);
    console.log(
      `| ${engine} | ${ladder} | ${cpu === "all" ? "12" : cpu} | ${sc} | ${fmt(median(p50))} / ${fmt(Math.min(...p50))} | ${fmt(median(p95))} / ${fmt(Math.max(...p95))} | ${fmt(median(over))} | ${runs.length} |`,
    );
  }
}
const any = [...groups.values()][0]?.[0];
if (any) console.log(`\nrefresh ocioso medido: ${any.idleRefreshHz} Hz; tela ${any.screen.w}x${any.screen.h} @${any.screen.dpr}x; fitZoom ${any.fitZoom}`);
