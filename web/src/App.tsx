import { useEffect, useState } from "react";
import { Activity, PlugZap, TriangleAlert } from "lucide-react";
import type { ApiError, Hello } from "./api/bindings";
import { createApi } from "./api/client";
import { Button } from "./components/ui/button";
import { Card, CardDescription, CardTitle } from "./components/ui/card";

const api = createApi();
const helloParams = { protocol_version: 1, client: "web" };

/**
 * p50/p95 of `n` sequential `app.hello` calls, in ms (SRS 12.2: p95 <= 5 ms local).
 * WebKit rounds `performance.now()` to 1 ms, so the mean over the whole run is shown too.
 */
async function measure(n: number) {
  const ms: number[] = [];
  const start = performance.now();
  for (let i = 0; i < n; i++) {
    const t = performance.now();
    await api.appHello(helloParams);
    ms.push(performance.now() - t);
  }
  const mean = ((performance.now() - start) / n).toFixed(3);
  ms.sort((a, b) => a - b);
  const at = (q: number) => (ms[Math.floor(q * n)] ?? 0).toFixed(2);
  return `n=${n} p50=${at(0.5)} ms p95=${at(0.95)} ms mean=${mean} ms`;
}

export function App() {
  const [hello, setHello] = useState<Hello>();
  const [error, setError] = useState<ApiError>();
  const [latency, setLatency] = useState<string>();

  useEffect(() => {
    api.appHello(helloParams).then(setHello, setError);
    if (import.meta.env.VITE_IPC_BENCH) measure(1000).then(setLatency, setError);
  }, []);

  return (
    <main className="mx-auto flex min-h-screen max-w-xl flex-col justify-center gap-4 p-8">
      <Card>
        <CardTitle className="flex items-center gap-2">
          <PlugZap aria-hidden /> {hello ? `${hello.name} ${hello.version}` : "Conectando ao núcleo..."}
        </CardTitle>
        <CardDescription className="mt-1">
          {hello ? `Protocolo ${hello.protocol_version}` : "Aguardando app.hello"}
        </CardDescription>
        {error && (
          <p role="alert" className="mt-3 flex items-center gap-2 text-sm text-red-700">
            <TriangleAlert aria-hidden /> {error.code}
          </p>
        )}
      </Card>
      <Card className="flex items-center justify-between gap-4">
        <CardDescription data-testid="latency">{latency ?? "Latência do comando ainda não medida"}</CardDescription>
        <Button variant="outline" size="sm" onClick={() => measure(200).then(setLatency, setError)}>
          <Activity aria-hidden /> Medir
        </Button>
      </Card>
    </main>
  );
}
