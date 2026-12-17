import type { CoreEvent } from "../api/bindings";

type Handler = (e: CoreEvent) => void;
type GapHandler = (topic: string) => void;

/**
 * Fans core events out to the interface and checks `seq` per topic (SRS §7.3). A repeated
 * or older `seq` is dropped, so a second subscription can never paint a delta twice. A
 * jump is a gap: gap handlers run before the event is delivered, so the owner of the
 * topic can stop applying it and reload with the matching command.
 */
export class EventBus {
  #last = new Map<string, number>();
  #handlers = new Set<Handler>();
  #gapHandlers = new Set<GapHandler>();

  on(h: Handler) {
    this.#handlers.add(h);
    return () => void this.#handlers.delete(h);
  }

  onGap(h: GapHandler) {
    this.#gapHandlers.add(h);
    return () => void this.#gapHandlers.delete(h);
  }

  readonly receive = (e: CoreEvent) => {
    const last = this.#last.get(e.topic);
    if (last !== undefined && e.seq <= last) return;
    // A task stream starts at 1; other topics count from whenever this window subscribed.
    const gap = last !== undefined ? e.seq !== last + 1 : e.topic.startsWith("task.stream:") && e.seq !== 1;
    this.#last.set(e.topic, e.seq);
    if (gap) for (const g of this.#gapHandlers) g(e.topic);
    for (const h of this.#handlers) h(e);
  };
}
