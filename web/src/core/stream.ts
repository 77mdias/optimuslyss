import { useSyncExternalStore } from "react";
import type { CoreEvent, StreamDelta, ToolStep } from "../api/bindings";

/** What has arrived of one running turn. A new object per frame, so React sees the change. */
export type Live = {
  text: string;
  reasoning: string;
  /** Tool steps so far, in order; a new state of a step replaces it (same `call_id`). */
  tools: ToolStep[];
  /** A `seq` gap: deltas stopped being applied; the turn is reloaded when it ends. */
  gap: boolean;
  /** `performance.now()` of the first reasoning and the first text delta. */
  reasoningAt?: number;
  textAt?: number;
};

const empty: Live = { text: "", reasoning: "", tools: [], gap: false };

/**
 * Deltas of every task, buffered outside React (plan §1 c). One `requestAnimationFrame`
 * applies the buffer, so a running reply renders at most once per frame no matter how
 * many batches arrive. Also records the delta-to-paint delay against `CoreEvent.at`.
 */
export class StreamStore {
  #live = new Map<string, Live>();
  #pending = new Map<string, { deltas: StreamDelta[]; at: string[] }>();
  #listeners = new Map<string, Set<() => void>>();
  #frame = 0;
  /** Delta-to-paint delays, ms (SRS §12.2 target: p95 <= 100 ms). Last 2000 kept. */
  readonly samples: number[] = [];

  get(taskId: string): Live | undefined {
    return this.#live.get(taskId);
  }

  readonly receive = (e: CoreEvent) => {
    if (e.data.kind !== "task_stream") return;
    const id = e.data.task_id;
    if (this.#live.get(id)?.gap) return;
    const p = this.#pending.get(id) ?? { deltas: [], at: [] };
    p.deltas.push(...e.data.deltas);
    p.at.push(e.at);
    this.#pending.set(id, p);
    if (!this.#frame) this.#frame = requestAnimationFrame(this.#flush);
  };

  /** Called by the event bus on a `task.stream:<id>` gap. */
  markGap(taskId: string) {
    this.#pending.delete(taskId);
    this.#set(taskId, { ...(this.#live.get(taskId) ?? empty), gap: true });
  }

  /** The turn ended and its message was reloaded from history. */
  forget(taskId: string) {
    this.#live.delete(taskId);
    this.#pending.delete(taskId);
  }

  /** Is some message on screen reading this task? Then it cleans up after reloading history. */
  watched(taskId: string) {
    return (this.#listeners.get(taskId)?.size ?? 0) > 0;
  }

  subscribe(taskId: string, cb: () => void) {
    const set = this.#listeners.get(taskId) ?? new Set();
    set.add(cb);
    this.#listeners.set(taskId, set);
    return () => {
      set.delete(cb);
      if (!set.size) this.#listeners.delete(taskId);
    };
  }

  #set(taskId: string, live: Live) {
    this.#live.set(taskId, live);
    for (const cb of this.#listeners.get(taskId) ?? []) cb();
  }

  readonly #flush = () => {
    this.#frame = 0;
    const now = performance.now();
    const at: string[] = [];
    for (const [id, p] of this.#pending) {
      const live = { ...(this.#live.get(id) ?? empty) };
      for (const d of p.deltas) {
        if (d.kind === "tool") {
          const step = d.tool;
          if (!step) continue;
          const at = live.tools.findIndex((x) => x.call_id === step.call_id);
          live.tools = at >= 0 ? live.tools.map((x, i) => (i === at ? step : x)) : [...live.tools, step];
        } else if (d.kind === "reasoning") {
          live.reasoning += d.text;
          live.reasoningAt ??= now;
        } else {
          live.text += d.text;
          live.textAt ??= now;
        }
      }
      at.push(...p.at);
      this.#set(id, live);
    }
    this.#pending.clear();
    // Dev only: rendering is synchronous for external stores, and a task queued from the
    // frame runs after paint, so it gives the delta-to-paint delay without a production cost.
    if (!import.meta.env.DEV) return;
    setTimeout(() => {
      const painted = performance.timeOrigin + performance.now();
      for (const a of at) this.samples.push(painted - Date.parse(a));
      if (this.samples.length > 2000) this.samples.splice(0, this.samples.length - 2000);
    }, 0);
  };

  /** p50/p95/max of the recorded delays, ms. */
  stats() {
    const s = [...this.samples].sort((a, b) => a - b);
    const q = (x: number) => Math.round(s[Math.min(s.length - 1, Math.floor(x * s.length))] ?? 0);
    return { n: s.length, p50: q(0.5), p95: q(0.95), max: Math.round(s.at(-1) ?? 0) };
  }
}

export function useLive(store: StreamStore, taskId: string | undefined): Live | undefined {
  return useSyncExternalStore(
    (cb) => (taskId ? store.subscribe(taskId, cb) : () => {}),
    () => (taskId ? store.get(taskId) : undefined),
  );
}
