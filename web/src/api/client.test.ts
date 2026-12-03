import { describe, expect, it, vi } from "vitest";
import { commands, type Hello } from "./bindings";
import { TauriTransport, WsTransport } from "./client";

const hello: Hello = { name: "Optimuslyss", version: "0.0.0", protocol_version: 1 };
const params = { protocol_version: 1, client: "test" };

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: vi.fn(async (cmd: string, args: unknown) => {
    expect(cmd).toBe("app_hello");
    expect(args).toEqual({ params });
    return hello;
  }),
}));

/** Minimal WebSocket stand-in that answers like `oly-server`. */
class FakeSocket extends EventTarget {
  sent: string[] = [];
  constructor(private reply: (req: { id: number; method: string; params: unknown }) => object | null) {
    super();
    queueMicrotask(() => this.dispatchEvent(new Event("open")));
  }
  send(data: string) {
    this.sent.push(data);
    const req = JSON.parse(data);
    const body = this.reply(req);
    if (body) {
      const msg = JSON.stringify({ jsonrpc: "2.0", id: req.id, ...body });
      queueMicrotask(() => this.dispatchEvent(new MessageEvent("message", { data: msg })));
    }
  }
  close() {
    this.dispatchEvent(new Event("close"));
  }
}

function ws(reply: ConstructorParameters<typeof FakeSocket>[0]) {
  const socket = new FakeSocket(reply);
  return { socket, transport: new WsTransport("ws://test/rpc", () => socket as unknown as WebSocket) };
}

describe("api client", () => {
  it("calls the same command over Tauri and WebSocket with the same type", async () => {
    const { socket, transport } = ws(() => ({ result: hello }));
    const viaWs = await commands(transport).appHello(params);
    const viaTauri = await commands(new TauriTransport()).appHello(params);
    expect(viaWs).toEqual(hello);
    expect(viaTauri).toEqual(viaWs);
    expect(JSON.parse(socket.sent[0] ?? "")).toEqual({ jsonrpc: "2.0", id: 1, method: "app.hello", params });
  });

  it("matches replies by id and rejects with the ApiError", async () => {
    const error = { code: "protocol_unsupported", message_key: "error.protocol_unsupported", params: {}, retryable: false };
    const { transport } = ws((req) =>
      req.id === 1 ? { result: hello } : { error: { code: -32000, message: error.code, data: error } },
    );
    const api = commands(transport);
    const [ok, failed] = await Promise.allSettled([api.appHello(params), api.appHello(params)]);
    expect(ok).toEqual({ status: "fulfilled", value: hello });
    expect(failed).toEqual({ status: "rejected", reason: error });
  });

  it("rejects pending calls when the socket closes", async () => {
    const { socket, transport } = ws(() => null);
    const call = commands(transport).appHello(params);
    await new Promise((r) => setTimeout(r));
    socket.close();
    await expect(call).rejects.toMatchObject({ code: "transport_closed", retryable: true });
  });
});
