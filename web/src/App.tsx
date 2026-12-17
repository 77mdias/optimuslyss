import { useEffect, useState } from "react";
import { commands } from "./api/bindings";
import { createApi } from "./api/client";
import { devMock } from "./api/mock";
import { Shell } from "./app/Shell";
import { TooltipProvider } from "./components/ui/misc";
import { CoreProvider, useCore, type Api } from "./core/core";

/** `VITE_MOCK_CORE=1`: the simulated core (plan §1 c); otherwise Tauri IPC or the WebSocket. */
const api: Api = import.meta.env.VITE_MOCK_CORE === "1" ? commands(devMock()) : createApi();

export function App({ core = api }: { core?: Api }) {
  return (
    <CoreProvider api={core}>
      <TooltipProvider>
        <Shell />
        {import.meta.env.VITE_IPC_BENCH && <IpcBench />}
        {import.meta.env.DEV && <LatencyProbe />}
      </TooltipProvider>
    </CoreProvider>
  );
}

/**
 * S-06 bench, kept from M0: p50/p95 of 1000 sequential `app.hello` (SRS 12.2: p95 <= 5 ms).
 * WebKit rounds `performance.now()` to 1 ms, so the mean over the run is shown too.
 */
function IpcBench() {
  const { api } = useCore();
  const [result, setResult] = useState<string>();
  useEffect(() => {
    void (async () => {
      const n = 1000;
      const ms: number[] = [];
      const start = performance.now();
      for (let i = 0; i < n; i++) {
        const t = performance.now();
        await api.appHello({ protocol_version: 1, client: "web" });
        ms.push(performance.now() - t);
      }
      const mean = ((performance.now() - start) / n).toFixed(3);
      ms.sort((a, b) => a - b);
      const at = (q: number) => (ms[Math.floor(q * n)] ?? 0).toFixed(2);
      setResult(`n=${n} p50=${at(0.5)} ms p95=${at(0.95)} ms mean=${mean} ms`);
    })();
  }, [api]);
  return (
    <output data-testid="latency" className="fixed bottom-2 right-2 rounded-md bg-surface px-2 py-1 font-mono text-xs shadow-overlay">
      {result ?? "…"}
    </output>
  );
}

/** Dev only: `__olyLatency()` in the console gives delta-to-paint p50/p95 (SRS 12.2: p95 <= 100 ms). */
function LatencyProbe() {
  const { streams } = useCore();
  useEffect(() => {
    (globalThis as { __olyLatency?: () => unknown }).__olyLatency = () => streams.stats();
  }, [streams]);
  return null;
}
