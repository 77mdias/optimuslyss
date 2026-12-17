import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { commands, type ApiError, type CoreEvent, type Transport } from "./bindings";

function transportError(code: string): ApiError {
  return { code, message_key: `errors.${code}`, params: {}, retryable: true };
}

/** Desktop: one Tauri command per catalog entry, so capabilities apply by name. */
export class TauriTransport implements Transport {
  call<T>(_method: string, command: string, params: unknown): Promise<T> {
    return invoke<T>(command, { params });
  }

  /** Stream commands take a `Channel`; the core keeps it until the webview drops it. */
  stream<T>(_method: string, command: string, params: unknown, onEvent: (event: CoreEvent) => void): Promise<T> {
    const onEventChannel = new Channel<CoreEvent>();
    onEventChannel.onmessage = onEvent;
    return invoke<T>(command, { params, onEvent: onEventChannel });
  }
}

type Pending = {
  resolve: (v: unknown) => void;
  reject: (e: ApiError) => void;
  timer: ReturnType<typeof setTimeout>;
};
type RpcReply = { id: number; method?: string; params?: unknown; result?: unknown; error?: { data?: ApiError } };

export type WsOptions = {
  /** Opens the socket; tests pass a fake. */
  socket?: (url: string, protocols?: string[]) => WebSocket;
  /**
   * Dev server token, sent as the `oly.token.<token>` subprotocol next to `oly.v1`: never in
   * the URL (logs, history) nor in storage.
   */
  token?: string;
  /** Per-call timeout after the socket is open. Default 30 s. */
  timeoutMs?: number;
};

/** Server: JSON-RPC 2.0 over one WebSocket. Rejects with an `ApiError`. */
export class WsTransport implements Transport {
  readonly #ws: WebSocket;
  readonly #open: Promise<void>;
  readonly #pending = new Map<number, Pending>();
  readonly #listeners = new Set<(event: CoreEvent) => void>();
  readonly #timeoutMs: number;
  #closed = false;
  #nextId = 1;

  constructor(url: string, { socket = (u, p) => new WebSocket(u, p), timeoutMs = 30_000, token }: WsOptions = {}) {
    this.#timeoutMs = timeoutMs;
    // No subprotocol without a token: a server that does not pick one would fail the handshake.
    this.#ws = token ? socket(url, ["oly.v1", `oly.token.${token}`]) : socket(url);
    this.#open = new Promise((resolve, reject) => {
      this.#ws.addEventListener("open", () => resolve(), { once: true });
      this.#ws.addEventListener("error", () => reject(transportError("transport_failed")), { once: true });
      this.#ws.addEventListener("close", () => reject(transportError("transport_closed")), { once: true });
    });
    this.#open.catch(() => {}); // surfaced by `call`; no unhandled rejection when idle
    this.#ws.addEventListener("message", (e: MessageEvent<string>) => {
      let reply: RpcReply;
      try {
        reply = JSON.parse(e.data) as RpcReply;
      } catch {
        return; // no id to match; the call times out
      }
      if (reply.method === "event") {
        for (const listener of this.#listeners) listener(reply.params as CoreEvent);
        return;
      }
      const p = this.#take(reply.id);
      if (!p) return;
      if (reply.error) p.reject(reply.error.data ?? transportError("rpc_error"));
      else p.resolve(reply.result);
    });
    this.#ws.addEventListener("close", () => {
      this.#closed = true;
      for (const id of [...this.#pending.keys()]) this.#take(id)?.reject(transportError("transport_closed"));
    });
  }

  #take(id: number): Pending | undefined {
    const p = this.#pending.get(id);
    if (!p) return undefined;
    this.#pending.delete(id);
    clearTimeout(p.timer);
    return p;
  }

  async call<T>(method: string, _command: string, params: unknown): Promise<T> {
    if (this.#closed) throw transportError("transport_closed");
    await this.#open;
    if (this.#closed) throw transportError("transport_closed");
    const id = this.#nextId++;
    return new Promise<T>((resolve, reject) => {
      const timer = setTimeout(() => this.#take(id)?.reject(transportError("timeout")), this.#timeoutMs);
      this.#pending.set(id, { resolve: resolve as (v: unknown) => void, reject, timer });
      this.#ws.send(JSON.stringify({ jsonrpc: "2.0", id, method, params }));
    });
  }

  /**
   * Events come as `method: "event"` notifications on the same socket, until it closes.
   * One subscription per connection: every listener gets every event of the socket.
   */
  async stream<T>(method: string, command: string, params: unknown, onEvent: (event: CoreEvent) => void): Promise<T> {
    this.#listeners.add(onEvent);
    try {
      return await this.call<T>(method, command, params);
    } catch (e) {
      this.#listeners.delete(onEvent);
      throw e;
    }
  }
}

/** Picks the transport for where the UI runs: Tauri webview or browser on the server. */
export function createApi() {
  if (isTauri()) return commands(new TauriTransport());
  const scheme = location.protocol === "https:" ? "wss" : "ws";
  // Dev only (the debug oly-server asks for it); a production build never inlines it.
  const token = import.meta.env.DEV ? import.meta.env.VITE_OLY_SERVER_TOKEN : undefined;
  return commands(new WsTransport(`${scheme}://${location.host}/rpc`, { token: token || undefined }));
}
