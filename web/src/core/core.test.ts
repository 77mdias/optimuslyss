import { describe, expect, it, vi } from "vitest";
import type { CoreEvent } from "../api/bindings";
import { MockTransport, turnCost } from "../api/mock";
import { errorText, hasKey, translate, type Params } from "../i18n";
import { parseRoute, routePath } from "../lib/router";
import { fmtMoney as fmtMoneyRaw, fmtTokens as fmtTokensRaw } from "../lib/format";
import { EventBus } from "./events";
import { StreamStore } from "./stream";
import { pendingTurns, withPending } from "./pending";

const ev = (topic: string, seq: number, text = "x"): CoreEvent => ({
  topic,
  seq,
  at: new Date().toISOString(),
  data: { kind: "task_stream", task_id: topic.split(":")[1] ?? "t", deltas: [{ kind: "text", text }] },
});

describe("EventBus", () => {
  it("drops a repeated seq, so a second subscription never applies a delta twice", () => {
    const bus = new EventBus();
    const seen = vi.fn();
    bus.on(seen);
    bus.receive(ev("task.stream:a", 1));
    bus.receive(ev("task.stream:a", 1));
    bus.receive(ev("task.stream:a", 2));
    expect(seen).toHaveBeenCalledTimes(2);
  });

  it("reports a gap before delivering, and a task stream must start at 1", () => {
    const bus = new EventBus();
    const order: string[] = [];
    bus.onGap((t) => order.push(`gap ${t}`));
    bus.on((e) => order.push(`event ${e.seq}`));
    bus.receive(ev("task.stream:a", 1));
    bus.receive(ev("task.stream:a", 3));
    bus.receive(ev("task.stream:b", 4));
    bus.receive({ ...ev("provider.status", 7), data: { kind: "provider_status", provider_id: "p", status: "connected", detail: null } });
    expect(order).toEqual(["event 1", "gap task.stream:a", "event 3", "gap task.stream:b", "event 4", "event 7"]);
  });
});

describe("StreamStore", () => {
  it("applies every batch of a frame in one render and records delta-to-paint", async () => {
    const store = new StreamStore();
    const notify = vi.fn();
    store.subscribe("a", notify);
    store.receive(ev("task.stream:a", 1, "Olá"));
    store.receive(ev("task.stream:a", 2, ", mundo"));
    expect(store.get("a")).toBeUndefined();
    await new Promise((r) => requestAnimationFrame(r));
    expect(notify).toHaveBeenCalledTimes(1);
    expect(store.get("a")?.text).toBe("Olá, mundo");
    await new Promise((r) => setTimeout(r, 5));
    expect(store.stats().n).toBe(2);
  });

  it("after a gap, ignores deltas of that task", async () => {
    const store = new StreamStore();
    store.receive(ev("task.stream:a", 1, "a"));
    await new Promise((r) => requestAnimationFrame(r));
    store.markGap("a");
    store.receive(ev("task.stream:a", 3, "b"));
    await new Promise((r) => requestAnimationFrame(r));
    expect(store.get("a")).toMatchObject({ text: "a", gap: true });
  });
});

describe("MockTransport", () => {
  it("prices a turn once, half up, with cache billed as input when unpriced (plan D16)", () => {
    const usage = { input: 1204, output: 356, cache_read: 0, cache_write: 0, reasoning: 0 };
    expect(turnCost(usage, { input: 3_000_000, output: 15_000_000, cache_read: null, cache_write: null })).toBe(8952);
    expect(turnCost({ ...usage, input: 0, output: 0, cache_read: 1 }, { input: 500_000, output: 0, cache_read: null, cache_write: null })).toBe(1);
  });

  it("refuses non-http links in app.open_external", async () => {
    const mock = new MockTransport({ scenario: "empty" });
    await expect(mock.call("app.open_external", "", { url: "javascript:alert(1)" })).rejects.toMatchObject({ code: "invalid_params" });
    await expect(mock.call("app.open_external", "", { url: "https://u:p@example.com" })).rejects.toMatchObject({ code: "invalid_params" });
    await mock.call("app.open_external", "", { url: "https://example.com" });
    expect(mock.opened).toEqual(["https://example.com"]);
  });

  it("a new app.subscribe replaces the previous listener", async () => {
    const mock = new MockTransport({ scenario: "empty" });
    const a = vi.fn();
    const b = vi.fn();
    await mock.stream("app.subscribe", "", { topics: ["vault.status"] }, a);
    await mock.stream("app.subscribe", "", { topics: ["vault.status"] }, b);
    mock.emit("vault.status", { kind: "vault_status", state: "unlocked", source: "os_keyring" });
    expect(a).not.toHaveBeenCalled();
    expect(b).toHaveBeenCalledTimes(1);
  });
});

describe("format and i18n", () => {
  it("formats tokens and money as the design says", () => {
    // Intl puts no-break spaces in compact numbers and currency.
    const fmtTokens = (n: number, l: "pt-BR" | "en") => fmtTokensRaw(n, l).replace(/\s/g, " ");
    const fmtMoney = (n: number, l: "pt-BR" | "en") => fmtMoneyRaw(n, l).replace(/\s/g, " ");
    expect(fmtTokens(1204, "pt-BR")).toBe("1.204");
    expect(fmtTokens(120_000, "pt-BR")).toBe("120 mil");
    expect(fmtMoney(30_000, "pt-BR")).toBe("US$ 0,03");
    expect(fmtMoney(4_200, "pt-BR")).toBe("US$ 0,0042");
    expect(fmtMoney(50, "pt-BR")).toBe("< US$ 0,0001");
    expect(fmtMoney(0, "en")).toBe("$0.00");
  });

  it("plurals by count and interpolation", () => {
    expect(translate("pt-BR", "providers.add.success", { count: 1 })).toBe("Conectado. 1 modelo disponível.");
    expect(translate("en", "providers.add.success", { count: 3 })).toBe("Connected. 3 models available.");
    expect(translate("pt-BR", "chat.model.price", { input: "3,00", output: "15,00" })).toBe("US$ 3,00/15,00 por 1M");
  });
});

describe("router", () => {
  it("falls back to chat on a malformed hash", () => {
    expect(parseRoute("#/chat/%E0%A4%A")).toEqual({ page: "chat" });
    expect(parseRoute("#/providers/prv_1")).toEqual({ page: "providers", id: "prv_1" });
  });

  it("M2 routes keep the agent tab and the query, and round-trip", () => {
    const r = parseRoute("#/agents/agt_1/permissions?add=%2Fhome%2Fx");
    expect(r).toEqual({ page: "agents", id: "agt_1", tab: "permissions", q: "add=%2Fhome%2Fx" });
    expect(routePath(r)).toBe("/agents/agt_1/permissions?add=%2Fhome%2Fx");
    expect(parseRoute("#/agents/agt_1/nope")).toEqual({ page: "agents", id: "agt_1", tab: undefined, q: undefined });
    expect(parseRoute("#/settings/audit?decision=deny")).toEqual({ page: "settings", section: "audit", q: "decision=deny" });
    expect(parseRoute("#/settings/other")).toEqual({ page: "settings" });
    expect(routePath({ page: "mcp", id: "mcp 1" })).toBe("/mcp/mcp%201");
  });
});

describe("core error codes", () => {
  // Every code the core (b4, PR #29) sends as `errors.<code>`, in both languages.
  const CODES = [
    "invalid_api_key", "permission_denied", "insufficient_quota", "rate_limited", "network_unreachable", "timeout",
    "tls_error", "invalid_base_url", "not_openai_compatible", "provider_unavailable", "provider_redirect",
    "provider_protocol", "invalid_request", "vault_unavailable", "vault_locked", "vault_wrong_state", "source_unsupported",
    "duplicate_provider", "local_unreachable", "local_no_models", "local_unconfirmed", "model_not_found",
    "context_length_exceeded", "content_blocked", "stream_interrupted", "interrupted", "cancelled_by_user", "not_found",
    "confirmation_unavailable", "thread_busy", "key_lost", "wrong_password", "weak_password", "unknown",
    // Raised by the WebSocket transport itself.
    "transport_failed", "transport_closed", "rpc_error",
  ];

  it("has plain text for each, in pt-BR and en", () => {
    for (const code of CODES) {
      expect(hasKey(`errors.${code}`), code).toBe(true);
      expect(translate("en", `errors.${code}`), code).not.toBe(translate("pt-BR", `errors.${code}`));
    }
  });

  it("fills the params the core sends: host, and vendor by its shown name", () => {
    const t = (key: string, params?: Params) => translate("pt-BR", key, params);
    const e = (code: string, params: Record<string, string>) => ({ code, message_key: `errors.${code}`, params, retryable: true });
    expect(errorText(t, e("local_unreachable", { vendor: "ollama", host: "127.0.0.1:11434" }))).toBe(
      "O Ollama não está respondendo em 127.0.0.1:11434. Abra o Ollama e tente de novo.",
    );
    expect(errorText(t, e("local_no_models", { host: "127.0.0.1:11434" }))).toContain("ollama pull llama3.2");
    expect(errorText(t, e("invalid_api_key", { vendor: "Anthropic", host: "api.anthropic.com", status: "401" }))).toMatch(/^A Anthropic recusou/);
  });
});

describe("pending turns", () => {
  it("show the saved (redacted) user message until history has it, never twice", () => {
    const msg = (id: string, role: "user" | "agent", text: string, task?: string) => ({
      id,
      role,
      text,
      reasoning_text: null,
      created_at: "2026-12-17T10:00:00Z",
      turn: task ? { task_id: task, model: { provider_id: "p", model_id: "m" }, reasoning: null, status: "running" as const, error: null, usage: null, billing: "metered" as const, est_cost_musd: null, price_version: null, duration_ms: 0 } : null,
    });
    pendingTurns.set("t1", { threadId: "th", user: msg("u1", "user", "chave [REDACTED]"), agent: msg("pending:t1", "agent", "", "t1") });
    expect(withPending([], "th").map((m) => m.text)).toEqual(["chave [REDACTED]", ""]);
    expect(withPending([msg("u1", "user", "chave [REDACTED]")], "th").map((m) => m.id)).toEqual(["u1", "pending:t1"]);
    expect(withPending([msg("u1", "user", "x"), msg("a1", "agent", "oi", "t1")], "th").map((m) => m.id)).toEqual(["u1", "a1"]);
    pendingTurns.clear();
  });
});
