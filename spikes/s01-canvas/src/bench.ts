import type { ReactFlowInstance } from "@xyflow/react";
import { config } from "./config";

type Stats = {
  frames: number;
  p50Fps: number;
  p95Ms: number;
  meanFps: number;
  over20msPct: number;
  maxMs: number;
};

const frame = () => new Promise<number>((r) => requestAnimationFrame(r));
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

function quantile(sorted: number[], q: number): number {
  const i = Math.min(sorted.length - 1, Math.max(0, Math.ceil(q * sorted.length) - 1));
  return sorted[i] ?? NaN;
}

export function stats(intervals: number[]): Stats {
  const s = [...intervals].sort((a, b) => a - b);
  const total = intervals.reduce((a, b) => a + b, 0);
  const r = (x: number, d = 1) => Math.round(x * 10 ** d) / 10 ** d;
  return {
    frames: s.length,
    p50Fps: r(1000 / quantile(s, 0.5)),
    p95Ms: r(quantile(s, 0.95), 2),
    meanFps: r((s.length * 1000) / total),
    over20msPct: r((100 * s.filter((x) => x > 20).length) / s.length, 2),
    maxMs: r(s[s.length - 1] ?? NaN, 2),
  };
}

// Runs `step(elapsedMs)` once per animation frame for `ms`, recording frame intervals.
async function trace(ms: number, step: (elapsed: number) => void): Promise<number[]> {
  const out: number[] = [];
  const start = await frame();
  let prev = start;
  for (;;) {
    const t = await frame();
    out.push(t - prev);
    prev = t;
    if (t - start >= ms) return out;
    step(t - start);
  }
}

function mouse(target: EventTarget, type: string, x: number, y: number, buttons: number) {
  target.dispatchEvent(
    new MouseEvent(type, { bubbles: true, cancelable: true, view: window, clientX: x, clientY: y, button: 0, buttons }),
  );
}

function webglRenderer(): string {
  const gl = document.createElement("canvas").getContext("webgl");
  if (!gl) return "no webgl";
  const ext = gl.getExtension("WEBGL_debug_renderer_info");
  return String(gl.getParameter(ext ? ext.UNMASKED_RENDERER_WEBGL : gl.RENDERER));
}

export async function runBench(rf: ReactFlowInstance) {
  const pane = document.querySelector(".react-flow__pane");
  if (!pane) throw new Error("pane not found");
  const cx = innerWidth / 2;
  const cy = innerHeight / 2;
  const reset = async () => {
    await rf.fitView({ padding: 0.02, duration: 0 });
    await sleep(500);
  };

  await sleep(2000);
  const idle = stats(await trace(1000, () => {}));
  await reset();
  const fitZoom = rf.getZoom();

  // (a) pan: drag the empty pane around a circle (2 s per lap, 250 px radius).
  // The path is a closed circle, so the self-checks track the largest displacement, not the end point.
  const v0 = rf.getViewport();
  let panMax = 0;
  mouse(pane, "mousedown", cx, cy, 1);
  const pan = await trace(config.scenarioMs, (t) => {
    const v = rf.getViewport();
    panMax = Math.max(panMax, Math.hypot(v.x - v0.x, v.y - v0.y));
    const a = (t / 2000) * 2 * Math.PI;
    mouse(window, "mousemove", cx + 250 * Math.sin(a), cy + 250 * (1 - Math.cos(a)), 1);
  });
  mouse(window, "mouseup", cx, cy, 0);
  const panMoved = panMax > 100;
  await reset();

  // (b) zoom: wheel at the centre, bouncing between the fit zoom and 1.5x.
  let dir = -1;
  let zMin = Infinity;
  let zMax = 0;
  const zoom = await trace(config.scenarioMs, () => {
    const z = rf.getZoom();
    zMin = Math.min(zMin, z);
    zMax = Math.max(zMax, z);
    if (z >= 1.5) dir = 1;
    if (z <= fitZoom) dir = -1;
    pane.dispatchEvent(
      new WheelEvent("wheel", { bubbles: true, cancelable: true, view: window, clientX: cx, clientY: cy, deltaY: 40 * dir }),
    );
  });
  await reset();

  // (c) drag one node: grab the node closest to the centre and move it in a circle.
  let best: Element | null = null;
  let bestD = Infinity;
  for (const el of document.querySelectorAll(".react-flow__node")) {
    const b = el.getBoundingClientRect();
    const d = Math.hypot(b.x + b.width / 2 - cx, b.y + b.height / 2 - cy);
    if (d < bestD) [best, bestD] = [el, d];
  }
  if (!best) throw new Error("no node");
  const id = best.getAttribute("data-id") ?? "";
  const b = best.getBoundingClientRect();
  const [nx, ny] = [b.x + b.width / 2, b.y + b.height / 2];
  const p0 = rf.getNode(id)?.position ?? { x: 0, y: 0 };
  let dragMax = 0;
  mouse(best, "mousedown", nx, ny, 1);
  const drag = await trace(config.scenarioMs, (t) => {
    const p = rf.getNode(id)?.position ?? p0;
    dragMax = Math.max(dragMax, Math.hypot(p.x - p0.x, p.y - p0.y));
    const a = (t / 2000) * 2 * Math.PI;
    mouse(window, "mousemove", nx + 200 * Math.sin(a), ny + 200 * (1 - Math.cos(a)), 1);
  });
  mouse(window, "mouseup", nx, ny, 0);
  const nodeMoved = dragMax > 100;

  return {
    label: config.label,
    ladder: config.ladder,
    userAgent: navigator.userAgent,
    gpu: webglRenderer(),
    screen: { w: innerWidth, h: innerHeight, dpr: devicePixelRatio },
    domNodes: document.getElementsByTagName("*").length,
    idleRefreshHz: idle.p50Fps,
    fitZoom: Math.round(fitZoom * 1000) / 1000,
    // Self-check: the synthetic input really moved the canvas; otherwise the numbers mean nothing.
    sanity: { panMoved, zoomRange: [zMin, zMax].map((z) => Math.round(z * 100) / 100), nodeMoved },
    scenarios: { pan: stats(pan), zoom: stats(zoom), drag: stats(drag) },
  };
}
