import type { Edge, Node } from "@xyflow/react";

export const NODE_COUNT = 300;
export const EDGE_COUNT = 400;
export const NODE_W = 180;
export const NODE_H = 72;
const COLS = 20;
const GAP_X = 260;
const GAP_Y = 160;
const SEED = 0x5eed01;

const KINDS = [
  { icon: "λ", kind: "Function" },
  { icon: "⚙", kind: "Tool" },
  { icon: "✉", kind: "Message" },
  { icon: "⏱", kind: "Timer" },
  { icon: "◆", kind: "Branch" },
  { icon: "☰", kind: "Prompt" },
] as const;

export type StepData = { title: string; kind: string; icon: string };
export type StepNode = Node<StepData, "step">;

// mulberry32: tiny deterministic PRNG so every run sees the same graph.
function rng(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export function makeGraph(): { nodes: StepNode[]; edges: Edge[] } {
  const rand = rng(SEED);
  const nodes: StepNode[] = [];
  for (let i = 0; i < NODE_COUNT; i++) {
    const k = KINDS[Math.floor(rand() * KINDS.length)] ?? KINDS[0];
    nodes.push({
      id: `n${i}`,
      type: "step",
      position: {
        x: (i % COLS) * GAP_X + Math.round(rand() * 40),
        y: Math.floor(i / COLS) * GAP_Y + Math.round(rand() * 40),
      },
      width: NODE_W,
      height: NODE_H,
      data: { title: `${k.kind} step ${i + 1}`, kind: k.kind, icon: k.icon },
    });
  }

  // Mostly left-to-right links between nearby columns, like a real workflow.
  const edges: Edge[] = [];
  const seen = new Set<string>();
  while (edges.length < EDGE_COUNT) {
    const s = Math.floor(rand() * NODE_COUNT);
    const col = s % COLS;
    if (col === COLS - 1) continue;
    const dCol = 1 + Math.floor(rand() * Math.min(3, COLS - 1 - col));
    const dRow = Math.floor(rand() * 5) - 2;
    const t = s + dCol + dRow * COLS;
    if (t < 0 || t >= NODE_COUNT) continue;
    const sh = Math.floor(rand() * 2);
    const th = Math.floor(rand() * 2);
    const id = `e${s}-${sh}-${t}-${th}`;
    if (seen.has(id)) continue;
    seen.add(id);
    edges.push({ id, source: `n${s}`, target: `n${t}`, sourceHandle: `out-${sh}`, targetHandle: `in-${th}` });
  }
  return { nodes, edges };
}
