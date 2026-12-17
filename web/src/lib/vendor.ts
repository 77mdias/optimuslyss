import type { Provider, Vendor } from "../api/bindings";
import type { Status } from "../components/ui/misc";
import type { MessageKey, T } from "../i18n";

/** Vendor names are never translated, except the generic "compatible" family (design §5). */
export function vendorName(v: Vendor, t: T) {
  const names: Record<Vendor, string> = {
    anthropic: "Anthropic",
    openai: "OpenAI",
    gemini: "Google Gemini",
    openrouter: "OpenRouter",
    openai_compat: t("providers.add.vendor.openai_compat"),
    ollama: "Ollama",
    lmstudio: "LM Studio",
  };
  return names[v];
}

/** Host only, no path or query (design §9). */
export function hostOf(url: string | null) {
  return url && URL.canParse(url) ? new URL(url).host : "";
}

/** Provider state as icon + text (design §5.2 table). A local in `error` is "Parado". */
export function providerStatus(p: Provider, testing: boolean): { status: Status; label: MessageKey } {
  if (testing) return { status: "busy", label: "providers.status.testing" };
  switch (p.status) {
    case "connected":
    case "detected":
      return { status: "ok", label: p.kind === "local" ? "providers.status.running" : "providers.status.connected" };
    case "key_lost":
      return { status: "error", label: "providers.status.keyLost" };
    case "blocked":
      return { status: "error", label: "providers.status.blocked" };
    default:
      return p.kind === "local" ? { status: "stopped", label: "providers.status.stopped" } : { status: "error", label: "providers.status.error" };
  }
}
