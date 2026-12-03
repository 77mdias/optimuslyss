import { invoke, isTauri } from "@tauri-apps/api/core";
import { commands, type ApiError, type Transport } from "./bindings";

function transportError(code: string): ApiError {
  return { code, message_key: `error.${code}`, params: {}, retryable: true };
}

/** Desktop: one Tauri command per catalog entry, so capabilities apply by name. */
export class TauriTransport implements Transport {
  call<T>(_method: string, command: string, params: unknown): Promise<T> {
    return invoke<T>(command, { params });
  }
}

type Pending = { resolve: (v: unknown) => void; reject: (e: ApiError) => void };
type RpcReply = { id: number; result?: unknown; error?: { data?: ApiError } };

/** Server: JSON-RPC 2.0 over one WebSocket. Rejects with an `ApiError`. */
export class WsTransport implements Transport {
  readonly #ws: WebSocket;
  readonly #open: Promise<void>;
  readonly #pending = new Map<number, Pending>();
  #nextId = 1;

  constructor(url: string, socket: (url: string) => WebSocket = (u) => new WebSocket(u)) {
    this.#ws = socket(url);
    this.#open = new Promise((resolve, reject) => {
      this.#ws.addEventListener("open", () => resolve(), { once: true });
      this.#ws.addEventListener("error", () => reject(transportError("transport_failed")), { once: true });
    });
    this.#ws.addEventListener("message", (e: MessageEvent<string>) => {
      const reply = JSON.parse(e.data) as RpcReply;
      const p = this.#pending.get(reply.id);
      if (!p) return;
      this.#pending.delete(reply.id);
      if (reply.error) p.reject(reply.error.data ?? transportError("rpc_error"));
      else p.resolve(reply.result);
    });
    this.#ws.addEventListener("close", () => {
      for (const p of this.#pending.values()) p.reject(transportError("transport_closed"));
      this.#pending.clear();
    });
  }

  async call<T>(method: string, _command: string, params: unknown): Promise<T> {
    await this.#open;
    const id = this.#nextId++;
    return new Promise<T>((resolve, reject) => {
      this.#pending.set(id, { resolve: resolve as (v: unknown) => void, reject });
      this.#ws.send(JSON.stringify({ jsonrpc: "2.0", id, method, params }));
    });
  }
}

/** Picks the transport for where the UI runs: Tauri webview or browser on the server. */
export function createApi() {
  if (isTauri()) return commands(new TauriTransport());
  const scheme = location.protocol === "https:" ? "wss" : "ws";
  return commands(new WsTransport(`${scheme}://${location.host}/rpc`));
}
