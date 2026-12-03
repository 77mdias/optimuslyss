import { useEffect, useRef } from "react";
import { useStoreApi, type Edge } from "@xyflow/react";
import { NODE_H, NODE_W } from "./graph";

const handleY = (h: string | null | undefined) => (h?.endsWith("-1") ? 0.66 : 0.33);

// Ladder step 3: all edges in one <canvas> under the nodes, redrawn at most once per frame.
export function EdgeCanvas({ edges }: { edges: Edge[] }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const store = useStoreApi();

  useEffect(() => {
    const canvas = ref.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;
    let pending = 0;
    const draw = () => {
      pending = 0;
      const dpr = devicePixelRatio;
      const { width, height } = canvas.getBoundingClientRect();
      if (canvas.width !== Math.round(width * dpr)) canvas.width = Math.round(width * dpr);
      if (canvas.height !== Math.round(height * dpr)) canvas.height = Math.round(height * dpr);
      const { transform, nodeLookup } = store.getState();
      const [tx, ty, k] = transform;
      ctx.setTransform(dpr * k, 0, 0, dpr * k, dpr * tx, dpr * ty);
      ctx.clearRect(-tx / k, -ty / k, canvas.width / (dpr * k), canvas.height / (dpr * k));
      ctx.lineWidth = 1.5;
      ctx.strokeStyle = "#8a93a6";
      ctx.beginPath();
      for (const e of edges) {
        const s = nodeLookup.get(e.source)?.internals.positionAbsolute;
        const t = nodeLookup.get(e.target)?.internals.positionAbsolute;
        if (!s || !t) continue;
        const sx = s.x + NODE_W;
        const sy = s.y + NODE_H * handleY(e.sourceHandle);
        const tx2 = t.x;
        const ty2 = t.y + NODE_H * handleY(e.targetHandle);
        const c = Math.max(Math.abs(tx2 - sx) / 2, 25);
        ctx.moveTo(sx, sy);
        ctx.bezierCurveTo(sx + c, sy, tx2 - c, ty2, tx2, ty2);
      }
      ctx.stroke();
    };
    const schedule = () => {
      if (!pending) pending = requestAnimationFrame(draw);
    };
    schedule();
    const unsubscribe = store.subscribe(schedule);
    return () => {
      unsubscribe();
      cancelAnimationFrame(pending);
    };
  }, [edges, store]);

  return <canvas ref={ref} style={{ position: "absolute", inset: 0, width: "100%", height: "100%" }} />;
}
