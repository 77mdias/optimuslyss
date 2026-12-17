import { describe, expect, it, vi } from "vitest";
import { commands, type CoreEvent, type Hello } from "./bindings";
import { TauriTransport, WsTransport } from "./client";

const hello: Hello = { name: "Optimuslyss", version: "0.0.0", protocol_version: 1 };
const params = { protocol_version: 1, client: "test" };

const event: CoreEvent = {
  topic: "task.stream:tsk_1",
  seq: 1,
  at: "2026-12-16T00:00:00Z",
  data: { kind: "task_stream", task_id: "tsk_1", deltas: [{ kind: "text", text: "Olá" }] },
};

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  Channel: class {
    onmessage: (m: unknown) => void = () => {};
  },
  invoke: vi.fn(async (cmd: string, args: { params: unknown; onEvent?: { onmessage: (m: unknown) => void } }) => {
    if (cmd === "app_subscribe") {
      args.onEvent?.onmessage(event); // what the core does through the Channel
      return { topics: ["task.stream"] };
    }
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
    if (body) this.receive(JSON.stringify({ jsonrpc: "2.0", id: req.id, ...body }));
  }
  receive(data: string) {
    queueMicrotask(() => this.dispatchEvent(new MessageEvent("message", { data })));
  }
  close() {
    this.dispatchEvent(new Event("close"));
  }
}

function ws(reply: ConstructorParameters<typeof FakeSocket>[0], timeoutMs?: number) {
  const socket = new FakeSocket(reply);
  const transport = new WsTransport("ws://test/rpc", { socket: () => socket as unknown as WebSocket, timeoutMs });
  return { socket, transport };
}

describe("api client", () => {
  it("sends the dev token as a subprotocol, never in the URL, and nothing without one", () => {
    const opened: [string, string[] | undefined][] = [];
    const socket = (url: string, protocols?: string[]) => {
      opened.push([url, protocols]);
      return new FakeSocket(() => null) as unknown as WebSocket;
    };
    new WsTransport("ws://test/rpc", { socket, token: "t0k3n" });
    new WsTransport("ws://test/rpc", { socket });
    expect(opened).toEqual([
      ["ws://test/rpc", ["oly.v1", "oly.token.t0k3n"]],
      ["ws://test/rpc", undefined],
    ]);
  });

  it("calls the same command over Tauri and WebSocket with the same type", async () => {
    const { socket, transport } = ws(() => ({ result: hello }));
    const viaWs = await commands(transport).appHello(params);
    const viaTauri = await commands(new TauriTransport()).appHello(params);
    expect(viaWs).toEqual(hello);
    expect(viaTauri).toEqual(viaWs);
    expect(JSON.parse(socket.sent[0] ?? "")).toEqual({ jsonrpc: "2.0", id: 1, method: "app.hello", params });
  });

  it("matches replies by id and rejects with the ApiError", async () => {
    const error = { code: "protocol_unsupported", message_key: "errors.protocol_unsupported", params: {}, retryable: false };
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
    await expect(call).rejects.toMatchObject({ code: "transport_closed", message_key: "errors.transport_closed", retryable: true });
    await expect(commands(transport).appHello(params)).rejects.toMatchObject({ code: "transport_closed" });
  });

  it("rejects calls when the socket closes before opening", async () => {
    const { socket, transport } = ws(() => null);
    socket.close();
    await expect(commands(transport).appHello(params)).rejects.toMatchObject({ code: "transport_closed" });
  });

  it("ignores replies that are not JSON", async () => {
    const { socket, transport } = ws(() => null);
    const call = commands(transport).appHello(params);
    await new Promise((r) => setTimeout(r));
    socket.receive("not json");
    socket.receive(JSON.stringify({ jsonrpc: "2.0", id: 1, result: hello }));
    await expect(call).resolves.toEqual(hello);
  });

  it("streams events through a Tauri Channel", async () => {
    const got: CoreEvent[] = [];
    const sub = await commands(new TauriTransport()).appSubscribe({ topics: ["task.stream"] }, (e) => got.push(e));
    expect(sub).toEqual({ topics: ["task.stream"] });
    expect(got).toEqual([event]);
  });

  it("streams events from WebSocket notifications, beside the replies", async () => {
    const got: CoreEvent[] = [];
    const { socket, transport } = ws(() => null);
    const sub = commands(transport).appSubscribe({ topics: ["task.stream"] }, (e) => got.push(e));
    await new Promise((r) => setTimeout(r));
    socket.receive(JSON.stringify({ jsonrpc: "2.0", method: "event", params: event }));
    socket.receive(JSON.stringify({ jsonrpc: "2.0", id: 1, result: { topics: ["task.stream"] } }));
    await expect(sub).resolves.toEqual({ topics: ["task.stream"] });
    socket.receive(JSON.stringify({ jsonrpc: "2.0", method: "event", params: { ...event, seq: 2 } }));
    await new Promise((r) => setTimeout(r));
    expect(got.map((e) => e.seq)).toEqual([1, 2]);
  });

  it("drops the listener when the subscribe call fails", async () => {
    const got: CoreEvent[] = [];
    const error = { code: "not_implemented", message_key: "errors.not_implemented", params: {}, retryable: false };
    const { socket, transport } = ws(() => ({ error: { code: -32000, message: error.code, data: error } }));
    await expect(commands(transport).appSubscribe({ topics: [] }, (e) => got.push(e))).rejects.toEqual(error);
    socket.receive(JSON.stringify({ jsonrpc: "2.0", method: "event", params: event }));
    await new Promise((r) => setTimeout(r));
    expect(got).toEqual([]);
  });

  it("times out a call that gets no reply", async () => {
    const { transport } = ws(() => null, 10);
    await expect(commands(transport).appHello(params)).rejects.toMatchObject({ code: "timeout", retryable: true });
  });
});
