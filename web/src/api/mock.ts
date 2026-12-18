import type {
  AddApiKeyParams,
  ApiError,
  Billing,
  CatalogStatus,
  ChatHistoryParams,
  ChatSendParams,
  ChatSent,
  CoreEvent,
  DetectLocalParams,
  EventData,
  Message,
  MessagePage,
  Model,
  ModelList,
  ModelRef,
  OpenExternalParams,
  Price,
  Provider,
  ProviderStatus,
  ReasoningEffort,
  StreamDelta,
  TaskStatus,
  ThreadListParams,
  ThreadPage,
  ThreadSummary,
  TokenUsage,
  Transport,
  UsageRecord,
  UsageRow,
  UsageSummary,
  UsageSummaryParams,
  Vendor,
  VaultState,
  VaultStatus,
} from "./bindings";

/**
 * Simulated core (plan §1 c): answers every catalog command and emits `CoreEvent`s in the
 * same shape, streaming in 16-33 ms batches. Used by `VITE_MOCK_CORE=1` and by the tests.
 *
 * Triggers, so every state can be reached by hand:
 * - API key containing `invalid`, `denied`, `quota`, `offline`, `slow`, `vault`, `tls`, `down`
 *   or `dup` fails `provider.add_api_key` with the matching error;
 * - message containing `#fail-early`, `#fail-mid`, `#quota`, `#bad-key`, `#slow` or `#gap`
 *   fails or delays the turn, or drops one `seq` of its stream; `#long` answers ~20 kB;
 * - a turn on a stopped local server fails with `local_unreachable`.
 */
export type MockScenario =
  | "configured"
  | "empty"
  | "local"
  | "local_detected"
  | "local_no_models"
  | "needs_password"
  | "locked"
  | "keyring_unavailable"
  | "key_lost"
  | "boot_fail";

export type MockOptions = {
  scenario?: MockScenario;
  /** Delay of every call, ms. */
  callMs?: number;
  /** Delay of a key test (`provider.add_api_key`, `provider.test`), ms. */
  testMs?: number;
  /** Delay before the first delta, ms. */
  firstDeltaMs?: number;
  /** Delay before the first delta of a `#slow` message, ms. */
  slowMs?: number;
  /** Interval between stream batches, ms (min, max). */
  batchMs?: [number, number];
  /** Seed the configured scenarios with chats (false: providers but no chats, design 5.1-C). */
  seedThreads?: boolean;
  /** Models pulled in the local Ollama (default three; `[]` for `local_no_models`). */
  ollamaModels?: string[];
};

export const MOCK_PASSWORD = "correct horse battery";
const PRICES_AS_OF = "2026-12-10";
const PRICE_VERSION = "2026.12.10";
const OLD_PRICE_VERSION = "2026.12.01";

/** `otherUser`: the listener belongs to another OS user, so the core marks it `detected` (D6). */
type LocalServer = { vendor: "ollama" | "lmstudio"; host: string; port: number; running: boolean; models: string[]; otherUser: boolean };
type Thread = { summary: ThreadSummary; messages: Message[] };
type RunningTurn = {
  timer?: ReturnType<typeof setTimeout>;
  thread: Thread;
  message: Message;
  model: ModelRef;
  reasoning: ReasoningEffort | null;
  started: number;
  finish: (status: TaskStatus, error: ApiError | null) => void;
};

const err = (code: string, params: Record<string, string> = {}, retryable = true): ApiError => ({
  code,
  message_key: `errors.${code}`,
  params,
  retryable,
});

/** M2 made `chat.send.model` optional (the agent's default); the mock has no agents yet. */
type SendWithModel = ChatSendParams & { model: ModelRef };

function withModel(a: ChatSendParams): SendWithModel {
  if (!a.model) throw err("agent_no_model", {}, false);
  return { ...a, model: a.model };
}

const VENDOR_NAME: Record<Vendor, string> = {
  anthropic: "Anthropic",
  openai: "OpenAI",
  gemini: "Google Gemini",
  openrouter: "OpenRouter",
  openai_compat: "OpenAI-compatible",
  ollama: "Ollama",
  lmstudio: "LM Studio",
};

const HOST: Record<Vendor, string> = {
  anthropic: "api.anthropic.com",
  openai: "api.openai.com",
  gemini: "generativelanguage.googleapis.com",
  openrouter: "openrouter.ai",
  openai_compat: "",
  ollama: "127.0.0.1",
  lmstudio: "127.0.0.1",
};

const ALL_LEVELS: ReasoningEffort[] = ["off", "low", "medium", "high"];
const m = (
  id: string,
  label: string,
  context_window: number | null,
  price: Price | null,
  reasoning_levels: ReasoningEffort[] = [],
): Model => ({
  id,
  label,
  context_window,
  max_output_tokens: context_window ? 64_000 : null,
  price,
  reasoning_levels,
  default_reasoning: reasoning_levels.length ? (reasoning_levels.includes("medium") ? "medium" : (reasoning_levels[0] ?? null)) : null,
});
const p = (input: number, output: number, cache_read: number | null = null, cache_write: number | null = null): Price => ({
  input,
  output,
  cache_read,
  cache_write,
});

const API_MODELS: Record<Exclude<Vendor, "ollama" | "lmstudio">, Model[]> = {
  anthropic: [
    m("claude-sonnet-4-5", "Claude Sonnet 4.5", 200_000, p(3_000_000, 15_000_000, 300_000, 3_750_000), ALL_LEVELS),
    m("claude-haiku-4-5", "Claude Haiku 4.5", 200_000, p(1_000_000, 5_000_000, 100_000, 1_250_000)),
    m("claude-x-preview", "claude-x-preview", null, null),
  ],
  openai: [
    m("gpt-5", "GPT-5", 400_000, p(1_250_000, 10_000_000, 125_000), ["low", "medium", "high"]),
    m("gpt-5-mini", "GPT-5 mini", 400_000, p(250_000, 2_000_000, 25_000), ["low", "medium", "high"]),
  ],
  gemini: [m("gemini-2.5-pro", "Gemini 2.5 Pro", 1_048_576, p(1_250_000, 10_000_000), ["low", "high"])],
  openrouter: [
    m("anthropic/claude-sonnet-4.5", "Claude Sonnet 4.5 (OpenRouter)", 200_000, p(3_000_000, 15_000_000)),
    m("x/preview-model", "x/preview-model", 128_000, null),
  ],
  openai_compat: [m("served-model", "served-model", null, null)],
};

const FREE = p(0, 0);

function reply(prompt: string) {
  const topic = prompt.replace(/#[\w-]+/g, "").trim().slice(0, 80) || "isso";
  return [
    `Sobre **${topic}**, três pontos:\n\n`,
    "1. **Contexto**: o pedido tem um objetivo claro e dá para responder em partes.\n",
    "2. **Riscos**: confirme as premissas antes de mudar algo irreversível.\n",
    "3. **Próximo passo**: comece pelo menor teste que prova a ideia.\n\n",
    "Um exemplo em código:\n\n```ts\nexport function sum(values: number[]): number {\n  return values.reduce((a, b) => a + b, 0);\n}\n```\n\n",
    "| Opção | Custo | Risco |\n|---|---|---|\n| A | baixo | médio |\n| B | médio | baixo |\n\n",
    "Mais detalhes em [documentação](https://example.com/docs).",
  ].join("");
}

/** Cost in µUSD (plan D16): exact sum of tokens x price per million, divided once, half up. */
export function turnCost(u: TokenUsage, price: Price): number {
  const sum =
    u.input * price.input +
    u.output * price.output +
    u.cache_read * (price.cache_read ?? price.input) +
    u.cache_write * (price.cache_write ?? price.input);
  return Math.floor((sum + 500_000) / 1_000_000);
}

function dayOf(iso: string, offsetMin: number) {
  return new Date(Date.parse(iso) + offsetMin * 60_000).toISOString().slice(0, 10);
}

function daysAgo(n: number, hour = 10) {
  const d = new Date();
  d.setDate(d.getDate() - n);
  d.setHours(hour, 0, 0, 0);
  return d.toISOString();
}

export class MockTransport implements Transport {
  readonly opened: string[] = [];
  readonly calls: { method: string; params: unknown }[] = [];
  #o: Required<MockOptions>;
  #listener?: (e: CoreEvent) => void;
  #seq = new Map<string, number>();
  #vault: VaultStatus;
  #password = MOCK_PASSWORD;
  #wrong = 0;
  #keyringTries = 0;
  #helloFails: number;
  #providers: Provider[] = [];
  #models = new Map<string, Model[]>();
  #locals: LocalServer[] = [];
  #threads = new Map<string, Thread>();
  #turns = new Map<string, RunningTurn>();
  #usage: UsageRecord[] = [];
  #n = 100;
  #waitUntil = 0;
  /** Keys pasted in this session, redacted from chat messages as the core does. Never shown. */
  #knownKeys = new Set<string>();
  /** Local providers the owner confirmed with `provider.test`. */
  #confirmed = new Set<string>();
  /** The native confirmation of ★ commands: false = the owner pressed Cancel. */
  answerConfirm = true;

  constructor(options: MockOptions = {}) {
    this.#o = {
      scenario: "configured",
      callMs: 0,
      testMs: 0,
      firstDeltaMs: 300,
      slowMs: 31_000,
      batchMs: [16, 33],
      seedThreads: true,
      ollamaModels: ["llama3.2:3b", "qwen2.5-coder:7b", "mistral:7b"],
      ...options,
    };
    const s = this.#o.scenario;
    this.#helloFails = s === "boot_fail" ? 1 : 0;
    const vaultState: VaultState =
      s === "needs_password" ? "needs_password" : s === "locked" ? "locked" : s === "keyring_unavailable" ? "keyring_unavailable" : s === "key_lost" ? "key_lost" : "unlocked";
    this.#vault = { state: vaultState, source: s === "needs_password" || s === "locked" ? "password" : "os_keyring" };
    this.#locals = [
      {
        vendor: "ollama",
        host: "127.0.0.1",
        port: 11434,
        running: ["configured", "local", "local_detected", "key_lost"].includes(s),
        models: this.#o.ollamaModels,
        otherUser: s === "local_detected",
      },
      { vendor: "lmstudio", host: "127.0.0.1", port: 1234, running: s === "local_no_models", models: [], otherUser: false },
    ];
    if (s === "configured" || s === "key_lost" || s === "locked" || s === "boot_fail") this.#seed(s === "key_lost");
  }

  /** Test and dev hook: start or stop a local server. */
  setLocalRunning(vendor: "ollama" | "lmstudio", running: boolean) {
    const l = this.#locals.find((x) => x.vendor === vendor);
    if (l) l.running = running;
  }

  /** Test hook: emit an arbitrary event (e.g. to fake a `seq` gap). */
  emit(topic: string, data: EventData, seq?: number) {
    const next = seq ?? (this.#seq.get(topic) ?? 0) + 1;
    this.#seq.set(topic, next);
    this.#listener?.({ topic, seq: next, at: new Date().toISOString(), data });
  }

  #id(prefix: string) {
    return `${prefix}_${++this.#n}`;
  }

  #seed(keyLost: boolean) {
    const anthropic: Provider = {
      id: "prv_anthropic",
      kind: "api",
      vendor: "anthropic",
      billing: "metered",
      label: "Anthropic pessoal",
      base_url: null,
      key_hint: "a1b2",
      status: keyLost ? "key_lost" : "connected",
      status_detail: null,
    };
    const openrouter: Provider = {
      id: "prv_openrouter",
      kind: "api",
      vendor: "openrouter",
      billing: "metered",
      label: "OpenRouter",
      base_url: null,
      key_hint: "9f3c",
      status: keyLost ? "key_lost" : "error",
      status_detail: keyLost ? null : "invalid_api_key",
    };
    this.#providers.push(anthropic, openrouter);
    this.#models.set(anthropic.id, API_MODELS.anthropic);
    this.#models.set(openrouter.id, API_MODELS.openrouter);
    for (const l of this.#locals.filter((x) => x.running)) this.#upsertLocal(l);

    const sonnet = { provider_id: anthropic.id, model_id: "claude-sonnet-4-5" };
    const haiku = { provider_id: anthropic.id, model_id: "claude-haiku-4-5" };
    const llama = { provider_id: "loc_ollama", model_id: "llama3.2:3b" };
    const preview = { provider_id: openrouter.id, model_id: "x/preview-model" };

    const thread = (title: string, at: string, turns: [string, ModelRef, ReasoningEffort | null, string][]) => {
      if (!this.#o.seedThreads) return;
      const id = this.#id("thr");
      const t: Thread = { summary: { id, title, updated_at: at, last_model: null, busy: false }, messages: [] };
      for (const [q, model, reasoning, a] of turns) {
        t.messages.push({ id: this.#id("msg"), role: "user", text: q, reasoning_text: null, turn: null, created_at: at });
        const usage = { input: 1204, output: 356, cache_read: 0, cache_write: 0, reasoning: reasoning && reasoning !== "off" ? 120 : 0 };
        const { billing, cost, version } = this.#price(model, usage);
        t.messages.push({
          id: this.#id("msg"),
          role: "agent",
          text: a,
          reasoning_text: reasoning && reasoning !== "off" ? "Primeiro listo as premissas, depois comparo as opções." : null,
          turn: { task_id: this.#id("tsk"), model, reasoning, status: "done", error: null, usage, billing, est_cost_musd: cost, price_version: version, duration_ms: 4200 },
          created_at: at,
        });
        t.summary.last_model = model;
      }
      this.#threads.set(id, t);
    };
    thread("Plano de testes", daysAgo(0, 8), [["Monte um plano de testes para o login.", sonnet, "medium", reply("o plano de testes")]]);
    thread("Script de backup", daysAgo(1), [["Escreva um script de backup do meu banco.", haiku, null, reply("backup")]]);
    thread("Ideias de nome", daysAgo(4), [["Me dê ideias de nome para um app de notas.", llama, null, "- Nota Viva\n- Rascunho\n- Folha"]]);
    // A turn the app closed in the middle of: the core marks it `failed` with `interrupted`.
    const ideas = [...this.#threads.values()].find((x) => x.summary.title === "Ideias de nome");
    ideas?.messages.push(
      { id: this.#id("msg"), role: "user", text: "Mais curtos, por favor.", reasoning_text: null, turn: null, created_at: daysAgo(4) },
      {
        id: this.#id("msg"),
        role: "agent",
        text: "- Nota",
        reasoning_text: null,
        created_at: daysAgo(4),
        turn: { task_id: this.#id("tsk"), model: llama, reasoning: null, status: "failed", error: err("interrupted", {}, false), usage: null, billing: "local", est_cost_musd: null, price_version: null, duration_ms: 900 },
      },
    );
    thread("Revisar contrato de API", daysAgo(0, 7), [
      ["Revise este contrato e aponte riscos.", sonnet, "medium", reply("o contrato")],
      [
        "Agora resuma em uma linha, com um exemplo de Markdown perigoso.",
        llama,
        null,
        "Resumo: três riscos.\n\n# Título que vira h4\n\n<b>html cru</b> e <script>alert(1)</script>\n\n[link perigoso](javascript:alert(1)) · [site](https://example.com)\n\n![um gráfico](https://example.com/x.png)\n\n- [x] tarefa feita\n- [ ] tarefa aberta",
      ],
    ]);

    const rec = (day: number, model: ModelRef, input: number, output: number, cache = 0, reasoning = 0, version = PRICE_VERSION) => {
      const usage = { input, output, cache_read: cache, cache_write: Math.floor(cache / 20), reasoning };
      const { billing, cost } = this.#price(model, usage);
      this.#usage.push({ id: this.#id("use"), at: daysAgo(day), model, billing, usage, duration_ms: 3000, est_cost_musd: cost, price_version: cost === null ? null : version });
    };
    rec(0, sonnet, 420_000, 98_000, 300_000, 12_000);
    rec(0, llama, 40_000, 9_000);
    rec(1, sonnet, 210_000, 61_000, 80_000);
    rec(1, haiku, 120_000, 40_000);
    rec(2, llama, 100_000, 29_000);
    rec(3, preview, 40_000, 12_000);
    rec(12, sonnet, 270_000, 61_000, 460_000, 30_000, OLD_PRICE_VERSION);
  }

  #price(model: ModelRef, usage: TokenUsage): { billing: Billing; cost: number | null; version: string | null } {
    const provider = this.#providers.find((x) => x.id === model.provider_id);
    if (provider?.kind === "local" || model.provider_id.startsWith("loc_")) return { billing: "local", cost: 0, version: null };
    const price = this.#models.get(model.provider_id)?.find((x) => x.id === model.model_id)?.price ?? null;
    return { billing: "metered", cost: price ? turnCost(usage, price) : null, version: price ? PRICE_VERSION : null };
  }

  /** A server that answered a probe: `connected` for the same OS user or once confirmed, else `detected`. */
  #upsertLocal(l: LocalServer): Provider {
    const id = `loc_${l.vendor}`;
    const base_url = `http://${l.host}:${l.port}`;
    let existing = this.#providers.find((x) => x.id === id);
    const status: ProviderStatus = !l.otherUser || this.#confirmed.has(id) ? "connected" : "detected";
    const detail = null;
    if (existing) {
      if (existing.status !== status || existing.status_detail) {
        Object.assign(existing, { base_url, status, status_detail: detail });
        this.#status(existing);
      }
    }
    else {
      existing = { id, kind: "local", vendor: l.vendor, billing: "local", label: VENDOR_NAME[l.vendor], base_url, key_hint: null, status, status_detail: detail };
      this.#providers.push(existing);
      this.#status(existing);
    }
    this.#models.set(id, l.models.map((name) => m(name, name, 8192, FREE)));
    return existing;
  }

  #status(p: Provider) {
    this.emit("provider.status", { kind: "provider_status", provider_id: p.id, status: p.status, detail: p.status_detail });
  }

  /** Same as the core: a failed test or turn stores the error code in `status_detail`. */
  #fail(p: Provider, code: string) {
    Object.assign(p, { status: "error", status_detail: code });
    this.#status(p);
  }

  #local(p: Provider) {
    return this.#locals.find((x) => x.vendor === p.vendor);
  }

  /** Params the core puts on provider errors: `vendor` as shown, `host`, `status` when there is one. */
  #perr(p: Provider, code: string, extra: Record<string, string> = {}, retryable = false) {
    const host = p.base_url && URL.canParse(p.base_url) ? new URL(p.base_url).host : HOST[p.vendor];
    return err(code, { vendor: VENDOR_NAME[p.vendor], host, ...extra }, retryable);
  }

  // Transport ---------------------------------------------------------------

  async call<T>(method: string, _command: string, params: unknown): Promise<T> {
    this.calls.push({ method, params });
    if (this.#o.callMs) await new Promise((r) => setTimeout(r, this.#o.callMs));
    const result = await this.#handle(method, params);
    return structuredClone(result) as T;
  }

  /** One subscription per transport: a new `app.subscribe` replaces the previous listener. */
  async stream<T>(method: string, command: string, params: unknown, onEvent: (event: CoreEvent) => void): Promise<T> {
    this.#listener = onEvent;
    return this.call<T>(method, command, params);
  }

  async #handle(method: string, params: unknown): Promise<unknown> {
    switch (method) {
      case "app.hello":
        if (this.#helloFails-- > 0) throw err("core_unavailable");
        return { name: "Optimuslyss", version: "0.1.0-mock", protocol_version: 1 };
      case "app.subscribe": {
        const known = ["task.stream", "task.updated", "usage.recorded", "provider.status", "vault.status"];
        return { topics: (params as { topics: string[] }).topics.filter((t) => known.includes(t)) };
      }
      case "app.open_external": {
        const { url } = params as OpenExternalParams;
        const u = URL.canParse(url) ? new URL(url) : null;
        if (!u || !["https:", "http:"].includes(u.protocol) || u.username || u.password) throw err("invalid_params", { field: "url" }, false);
        this.opened.push(url);
        return {};
      }
      case "catalog.status":
        return { version: PRICE_VERSION, published_at: `${PRICES_AS_OF}T00:00:00Z`, source: "embedded", prices_as_of: PRICES_AS_OF } satisfies CatalogStatus;
      case "vault.status":
        if (this.#vault.state === "keyring_unavailable" && this.#keyringTries++ > 0) this.#vault = { state: "unlocked", source: "os_keyring" };
        return this.#vault;
      case "vault.unlock": {
        const { password } = params as { password: string };
        if (this.#vault.state !== "locked") throw err("vault_wrong_state", {}, false);
        // Inside the wait even the right password is refused, as in the core.
        const left = Math.ceil((this.#waitUntil - Date.now()) / 1000);
        if (left > 0) throw err("wrong_password", { retry_after_seconds: String(left) }, true);
        if (password !== this.#password) {
          this.#wrong++;
          const wait = Math.min(2 ** (this.#wrong - 1), 30);
          this.#waitUntil = Date.now() + wait * 1000;
          throw err("wrong_password", { retry_after_seconds: String(wait) }, true);
        }
        this.#wrong = 0;
        this.#vault = { state: "unlocked", source: "password" };
        this.emit("vault.status", { kind: "vault_status", ...this.#vault });
        return this.#vault;
      }
      case "vault.set_password": {
        const { password } = params as { password: string };
        if (this.#vault.state !== "needs_password") throw err("vault_wrong_state", {}, false);
        if ([...password].length < 12) throw err("weak_password", {}, false);
        this.#password = password;
        this.#vault = { state: "unlocked", source: "password" };
        this.emit("vault.status", { kind: "vault_status", ...this.#vault });
        return this.#vault;
      }
      case "provider.list":
        return { providers: this.#providers };
      case "provider.add_api_key":
        return this.#addKey(params as AddApiKeyParams);
      case "provider.detect_local":
        return this.#detect(params as DetectLocalParams);
      case "provider.test": {
        const provider = this.#provider((params as { provider_id: string }).provider_id);
        if (this.#o.testMs) await new Promise((r) => setTimeout(r, this.#o.testMs));
        if (provider.kind === "local") {
          const l = this.#local(provider);
          if (!l?.running) this.#fail(provider, "local_unreachable");
          else if (!l.models.length) this.#fail(provider, "local_no_models");
          else {
            this.#confirmed.add(provider.id); // a passing test is the owner's confirmation (S-16)
            Object.assign(provider, { status: "connected", status_detail: null });
            this.#status(provider);
          }
        } else if (provider.status !== "key_lost" && provider.status_detail !== "invalid_api_key") {
          Object.assign(provider, { status: "connected", status_detail: null });
          this.#status(provider);
        } else if (provider.status !== "key_lost") {
          this.#status(provider);
        }
        return provider;
      }
      case "provider.remove": {
        const { provider_id } = params as { provider_id: string };
        this.#provider(provider_id);
        if (!this.answerConfirm) throw err("cancelled_by_user", {}, false);
        this.#providers = this.#providers.filter((x) => x.id !== provider_id);
        this.#models.delete(provider_id);
        return {};
      }
      case "model.list": {
        const provider = this.#provider((params as { provider_id: string }).provider_id);
        const l = provider.kind === "local" ? this.#local(provider) : undefined;
        if (l && !l.running) throw this.#perr(provider, "local_unreachable", {}, true);
        if (l && !l.models.length) throw err("local_no_models", { host: `${l.host}:${l.port}` }, false);
        return { models: this.#models.get(provider.id) ?? [], prices_as_of: PRICES_AS_OF } satisfies ModelList;
      }
      case "thread.list": {
        const { cursor, limit } = params as ThreadListParams;
        const all = [...this.#threads.values()].map((t) => t.summary).sort((a, b) => b.updated_at.localeCompare(a.updated_at));
        const start = Number(cursor ?? 0);
        const end = start + Math.min(limit ?? 50, 200);
        return { threads: all.slice(start, end), next_cursor: end < all.length ? String(end) : null } satisfies ThreadPage;
      }
      case "thread.rename": {
        const { thread_id, title } = params as { thread_id: string; title: string };
        if (!title.trim() || [...title].length > 100) throw err("invalid_params", { field: "title" }, false);
        this.#thread(thread_id).summary.title = title;
        return {};
      }
      case "thread.delete":
        if (this.#thread((params as { thread_id: string }).thread_id).summary.busy) throw err("thread_busy", {}, false);
        this.#threads.delete((params as { thread_id: string }).thread_id);
        return {};
      case "chat.history": {
        const { thread_id, cursor, limit } = params as ChatHistoryParams;
        const all = this.#thread(thread_id).messages;
        const end = cursor ? Number(cursor) : all.length;
        const start = Math.max(0, end - Math.min(limit ?? 50, 200));
        return { messages: all.slice(start, end), next_cursor: start > 0 ? String(start) : null } satisfies MessagePage;
      }
      case "chat.send":
        return this.#send(withModel(params as ChatSendParams));
      case "task.cancel": {
        const turn = this.#turns.get((params as { task_id: string }).task_id);
        turn?.finish("cancelled", null);
        return {};
      }
      case "usage.summary":
        return this.#summary(params as UsageSummaryParams);
      default:
        throw err("not_implemented", {}, false);
    }
  }

  #provider(id: string) {
    const provider = this.#providers.find((x) => x.id === id);
    if (!provider) throw err("not_found", { kind: "provider" }, false);
    return provider;
  }

  #thread(id: string) {
    const t = this.#threads.get(id);
    if (!t) throw err("not_found", { kind: "thread" }, false);
    return t;
  }

  async #addKey(a: AddApiKeyParams): Promise<Provider> {
    if (this.#o.testMs) await new Promise((r) => setTimeout(r, this.#o.testMs));
    if (this.#vault.state === "locked") throw err("vault_locked");
    const vendor = VENDOR_NAME[a.vendor];
    const host = a.base_url ? (URL.canParse(a.base_url) ? new URL(a.base_url).host : a.base_url) : HOST[a.vendor];
    const at = { vendor, host };
    if (a.vendor === "openai_compat" && !/^https?:\/\/[^/\s]+/.test(a.base_url ?? "")) throw err("invalid_base_url", {}, false);
    const k = a.key.toLowerCase();
    const trigger: [string, ApiError][] = [
      ["invalid", err("invalid_api_key", { ...at, status: "401" }, false)],
      ["denied", err("permission_denied", { ...at, status: "403" }, false)],
      ["quota", err("insufficient_quota", { ...at, status: "429" }, false)],
      ["offline", err("network_unreachable", at, true)],
      ["slow", err("timeout", at, true)],
      ["vault", err("vault_unavailable", {}, true)],
      ["tls", err("tls_error", at, false)],
      ["down", err("provider_unavailable", { ...at, status: "503" }, true)],
      ["redirect", err("provider_redirect", { ...at, status: "302" }, false)],
      ["compat", err("not_openai_compatible", { ...at, status: "404" }, false)],
      ["dup", err("duplicate_provider", { label: this.#providers[0]?.label ?? vendor }, false)],
    ];
    const hit = trigger.find(([word]) => k.includes(word));
    if (hit) throw hit[1];
    this.#knownKeys.add(a.key);
    if (a.provider_id) {
      const existing = this.#provider(a.provider_id);
      if (existing.vendor !== a.vendor) throw err("invalid_params", {}, false);
      Object.assign(existing, { key_hint: a.key.slice(-4), status: "connected", status_detail: null });
      return existing;
    }
    const provider: Provider = {
      id: this.#id("prv"),
      kind: "api",
      vendor: a.vendor,
      billing: "metered",
      label: a.label.trim() || vendor,
      base_url: a.vendor === "openai_compat" ? a.base_url : null,
      key_hint: a.key.slice(-4),
      status: "connected",
      status_detail: null,
    };
    this.#providers.push(provider);
    this.#models.set(provider.id, a.vendor in API_MODELS ? API_MODELS[a.vendor as keyof typeof API_MODELS] : []);
    return provider;
  }

  async #detect({ endpoint }: DetectLocalParams) {
    if (this.#o.testMs) await new Promise((r) => setTimeout(r, this.#o.testMs));
    const found: Provider[] = [];
    if (endpoint) {
      const l = this.#locals.find((x) => x.vendor === endpoint.vendor);
      if (l && l.running && endpoint.port === l.port && ["127.0.0.1", "localhost", "::1"].includes(endpoint.host)) found.push(this.#upsertLocal(l));
      return { providers: found };
    }
    // The core only adds or updates the servers that answered; a silent one keeps its state.
    for (const l of this.#locals) if (l.running) found.push(this.#upsertLocal(l));
    return { providers: found };
  }

  #send(a: SendWithModel): ChatSent {
    if (!a.text.trim()) throw err("invalid_params", { field: "text" }, false);
    const p = this.#provider(a.model.provider_id);
    if (p.status === "detected") throw err("local_unconfirmed", {}, false);
    if (p.status === "key_lost") throw err("key_lost", {}, false);
    const now = new Date().toISOString();
    let thread = a.thread_id ? this.#thread(a.thread_id) : undefined;
    if (thread?.summary.busy) throw err("thread_busy", {}, false);
    // The core redacts known keys before saving and sending (threat model, b4).
    let text = a.text;
    for (const k of this.#knownKeys) text = text.split(k).join("[REDACTED]");
    if (!thread) {
      const id = this.#id("thr");
      thread = { summary: { id, title: [...text.trim()].slice(0, 80).join(""), updated_at: now, last_model: a.model, busy: false }, messages: [] };
      this.#threads.set(id, thread);
    }
    const user: Message = { id: this.#id("msg"), role: "user", text, reasoning_text: null, turn: null, created_at: now };
    thread.messages.push(user);
    Object.assign(thread.summary, { updated_at: now, last_model: a.model, busy: true });
    const task_id = this.#id("tsk");
    const { billing } = this.#price(a.model, { input: 0, output: 0, cache_read: 0, cache_write: 0, reasoning: 0 });
    const message: Message = {
      id: this.#id("msg"),
      role: "agent",
      text: "",
      reasoning_text: null,
      turn: { task_id, model: a.model, reasoning: a.reasoning, status: "running", error: null, usage: null, billing, est_cost_musd: null, price_version: null, duration_ms: 0 },
      created_at: now,
    };
    thread.messages.push(message);
    this.#run(task_id, thread, message, a);
    // As the core: the text as saved, with known keys already [REDACTED].
    return { task_id, thread_id: thread.summary.id, message_id: user.id, text };
  }

  #run(task_id: string, thread: Thread, message: Message, a: SendWithModel) {
    const topic = `task.stream:${task_id}`;
    const provider = this.#providers.find((x) => x.id === a.model.provider_id);
    const model = this.#models.get(a.model.provider_id)?.find((x) => x.id === a.model.model_id);
    // `#long`: a ~20 kB reply, to measure delta-to-paint when Markdown is re-parsed every frame.
    const text = a.text.includes("#long") ? Array.from({ length: 38 }, () => reply(a.text)).join("\n\n") : reply(a.text);
    const reasoningText = model?.reasoning_levels.length && a.reasoning !== "off" ? "Vou separar o pedido em partes e checar as premissas de cada uma antes de responder." : "";
    const tag = (t: string) => a.text.includes(t);
    let pos = 0;
    let rpos = 0;
    let skipped = false;

    const usageNow = (): TokenUsage => {
      const input = Math.ceil(thread.messages.reduce((n, x) => n + x.text.length, 0) / 4) + 200;
      const reasoning = Math.ceil(rpos / 4);
      return { input, output: Math.ceil(pos / 4) + reasoning, cache_read: provider?.vendor === "anthropic" ? 512 : 0, cache_write: 0, reasoning };
    };

    const turn: RunningTurn = {
      thread,
      message,
      model: a.model,
      reasoning: a.reasoning,
      started: Date.now(),
      finish: (status, error) => {
        clearTimeout(turn.timer);
        if (!this.#turns.delete(task_id)) return;
        const usage = status === "cancelled" || (status === "failed" && pos === 0) ? null : usageNow();
        const { billing, cost, version } = this.#price(a.model, usage ?? { input: 0, output: 0, cache_read: 0, cache_write: 0, reasoning: 0 });
        message.text = text.slice(0, pos);
        message.reasoning_text = rpos ? reasoningText.slice(0, rpos) : null;
        message.turn = {
          task_id,
          model: a.model,
          reasoning: a.reasoning,
          status,
          error,
          usage,
          billing,
          est_cost_musd: usage ? cost : null,
          price_version: usage ? version : null,
          duration_ms: Date.now() - turn.started,
        };
        thread.summary.busy = false;
        this.emit("task.updated", { kind: "task_updated", task_id, thread_id: thread.summary.id, status, message_id: message.id, error });
        if (usage) {
          const record: UsageRecord = { id: this.#id("use"), at: new Date().toISOString(), model: a.model, billing, usage, duration_ms: message.turn.duration_ms, est_cost_musd: cost, price_version: version };
          this.#usage.push(record);
          this.emit("usage.recorded", { kind: "usage_recorded", ...record });
        }
      },
    };
    this.#turns.set(task_id, turn);

    const fail = (e: ApiError) => turn.finish("failed", e);
    const failAt = tag("#fail-mid") ? Math.floor(text.length * 0.4) : Infinity;
    const [lo, hi] = this.#o.batchMs;

    const batch = () => {
      const deltas: StreamDelta[] = [];
      if (rpos < reasoningText.length) {
        const n = 4 + Math.floor(Math.random() * 10);
        deltas.push({ kind: "reasoning", text: reasoningText.slice(rpos, rpos + n) });
        rpos = Math.min(reasoningText.length, rpos + n);
      } else {
        const n = 3 + Math.floor(Math.random() * 12);
        deltas.push({ kind: "text", text: text.slice(pos, pos + n) });
        pos = Math.min(text.length, pos + n);
      }
      message.text = text.slice(0, pos);
      message.reasoning_text = rpos ? reasoningText.slice(0, rpos) : null;
      if (tag("#gap") && !skipped && pos > text.length / 3) {
        skipped = true;
        this.#seq.set(topic, (this.#seq.get(topic) ?? 0) + 1); // a dropped batch: the next seq jumps
      } else {
        this.emit(topic, { kind: "task_stream", task_id, deltas });
      }
      if (pos >= failAt) return fail(provider ? this.#perr(provider, "stream_interrupted", {}, true) : err("stream_interrupted"));
      if (pos >= text.length) return turn.finish("done", null);
      turn.timer = setTimeout(batch, lo + Math.random() * (hi - lo));
    };

    const start = () => {
      if (!provider || !model) return fail(err("model_not_found", { model: a.model.model_id }, false));
      if (provider.kind === "local") {
        const l = this.#local(provider);
        if (!l?.running) {
          this.#fail(provider, "local_unreachable");
          return fail(this.#perr(provider, "local_unreachable", {}, true));
        }
      }
      if (tag("#fail-early")) return fail(this.#perr(provider, "network_unreachable", {}, true));
      if (tag("#quota")) return fail(this.#perr(provider, "insufficient_quota", { status: "429" }));
      if (tag("#bad-key")) {
        this.#fail(provider, "invalid_api_key");
        return fail(this.#perr(provider, "invalid_api_key", { status: "401" }));
      }
      batch();
    };
    turn.timer = setTimeout(start, tag("#slow") ? this.#o.slowMs : this.#o.firstDeltaMs);
  }

  #summary(a: UsageSummaryParams): UsageSummary {
    const rows = new Map<string, UsageRow>();
    const versions = new Set<string>();
    for (const r of this.#usage) {
      const day = dayOf(r.at, a.utc_offset_minutes);
      if (day < a.from || day > a.to) continue;
      const key = a.group_by.map((g) => (g === "day" ? day : g === "provider" ? r.model.provider_id : r.model.model_id)).join("|");
      const row = rows.get(key) ?? {
        day: a.group_by.includes("day") ? day : null,
        provider_id: a.group_by.includes("provider") ? r.model.provider_id : null,
        model_id: a.group_by.includes("model") ? r.model.model_id : null,
        turns: 0,
        input_tokens: 0,
        output_tokens: 0,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
        reasoning_tokens: 0,
        est_cost_musd: 0,
        unpriced_turns: 0,
      };
      row.turns++;
      row.input_tokens += r.usage.input;
      row.output_tokens += r.usage.output;
      row.cache_read_tokens += r.usage.cache_read;
      row.cache_write_tokens += r.usage.cache_write;
      row.reasoning_tokens += r.usage.reasoning;
      if (r.est_cost_musd === null) row.unpriced_turns++;
      else row.est_cost_musd += r.est_cost_musd;
      if (r.price_version) versions.add(r.price_version);
      rows.set(key, row);
    }
    return { rows: [...rows.values()], currency: "USD", prices_as_of: PRICES_AS_OF, price_versions: [...versions].sort() };
  }
}

/** Dev scenario from `?mock=<scenario>`; slower calls so loading states are visible. */
export function devMock() {
  const scenario = (new URLSearchParams(location.search).get("mock") ?? "configured") as MockScenario;
  const mock = new MockTransport({ scenario, callMs: 120, testMs: 900, firstDeltaMs: 600 });
  (globalThis as { __olyMock?: MockTransport }).__olyMock = mock;
  return mock;
}
