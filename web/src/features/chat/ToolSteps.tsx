import type { ReactNode } from "react";
import { Ban, Check, CircleAlert, CircleStop, LoaderCircle, UserX } from "lucide-react";
import type { Agent, Approval, ToolStep } from "../../api/bindings";
import { errorText, hasKey, useT, type MessageKey, type T } from "../../i18n";
import { usePrefs } from "../../lib/prefs";
import { routePath } from "../../lib/router";
import { cn } from "../../lib/utils";
import { ApprovalCard } from "./ApprovalCard";

/** From 6 steps on, they fold into one "N passos" with the last one in view (design 5.10.3). */
const GROUP_FROM = 6;

const ICON = { running: LoaderCircle, done: Check, failed: CircleAlert, denied: Ban, denied_by_user: UserX, cancelled: CircleStop, waiting_approval: LoaderCircle };

/** `mcp__<server>__<tool>` → its parts. */
function mcpName(name: string) {
  const m = /^mcp__(.+?)__(.+)$/.exec(name);
  return m ? { server: m[1] ?? "", tool: m[2] ?? "" } : undefined;
}

/** Verb of a step in a tense: "Leu" (done), "Lendo…" (running), "ler" (in "Negado: ler …"). */
export function stepVerb(t: T, step: ToolStep, form: "done" | "running" | "inf") {
  const mcp = mcpName(step.name);
  const suffix = form === "done" ? "" : `.${form}`;
  if (mcp) return t(`step.mcp${suffix}` as MessageKey, mcp);
  const key = `step.${step.name}${suffix}`;
  return hasKey(key) ? t(key) : t("step.other", { tool: step.name });
}

function size(bytes: number, lang: string) {
  return bytes >= 1024 ? `${new Intl.NumberFormat(lang, { maximumFractionDigits: 1 }).format(bytes / 1024)} KB` : `${bytes} B`;
}

/** Parent folder of a denied path, for "Liberar esta pasta…". */
const parent = (p: string) => p.replace(/\/[^/]*$/, "") || p;

function StepLine({ step, agent }: { step: ToolStep; agent?: Agent }) {
  const t = useT();
  const { lang } = usePrefs();
  const Icon = ICON[step.status];
  const mcp = !!mcpName(step.name);
  const reason = step.error ? (hasKey(`audit.reason.${step.error.code}`) ? t(`audit.reason.${step.error.code}` as MessageKey) : errorText(t, step.error)) : undefined;
  const memory = step.kind === "memory" && step.name === "memory_save" && step.input_preview;
  const meta: string[] = [];
  if (step.status === "done" && step.duration_ms !== null && step.duration_ms >= 1000) meta.push(t("step.seconds", { seconds: Math.round(step.duration_ms / 100) / 10 }));
  if (step.exit_code !== null) meta.push(t("step.exit", { code: step.exit_code }));

  let head: ReactNode;
  if (step.status === "denied" || step.status === "denied_by_user")
    head = (
      <>
        <span className="font-medium">{t(step.status === "denied" ? "step.denied" : "step.deniedByUser")}:</span> {stepVerb(t, step, "inf")}{" "}
        {!mcp && <span className="break-all font-mono">{step.target}</span>}
      </>
    );
  else
    head = (
      <>
        <span className="font-medium">{step.status === "running" ? stepVerb(t, step, "running") : stepVerb(t, step, "done")}</span>
        {step.status === "failed" && <span className="font-medium"> · {t("step.failed")}</span>}
        {step.status === "cancelled" && <span> · {t("step.cancelled")}</span>}
        {memory ? (
          <>
            : <q>{step.input_preview}</q>
          </>
        ) : (
          !mcp && <span className="break-all font-mono"> {step.target}</span>
        )}
      </>
    );

  const hasDetails = !!(step.input_preview || step.output_preview) && !memory;
  const cut = step.output_bytes !== null && step.output_preview !== null && step.output_bytes > new TextEncoder().encode(step.output_preview).length;
  const muted = step.status === "denied" || step.status === "denied_by_user" || step.status === "cancelled";
  const line = (
    <span className={cn("flex min-w-0 items-start gap-2", muted && "text-muted")}>
      <Icon aria-hidden className={cn("mt-0.5 size-3.5 shrink-0", step.status === "running" && "spin", step.status === "failed" && "text-destructive")} />
      <span className="min-w-0">
        {head}
        {meta.length > 0 && <span className="text-muted"> · {meta.join(" · ")}</span>}
        {reason && <span className="block text-muted">{reason}</span>}
      </span>
    </span>
  );

  return (
    <li className="text-sm">
      {hasDetails ? (
        <details>
          <summary className="cursor-pointer list-none [&::-webkit-details-marker]:hidden">
            {line}
            <span className="sr-only">{t("step.details", { step: stepVerb(t, step, "done") })}</span>
          </summary>
          <div className="ml-5 mt-1 flex flex-col gap-1">
            {step.input_preview && <Preview label={t("step.input")} text={step.input_preview} />}
            {step.output_preview && <Preview label={t("step.output")} text={step.output_preview} />}
            {cut && step.output_bytes !== null && <p className="text-xs text-muted">{t("step.cut", { size: size(step.output_bytes, lang) })}</p>}
          </div>
        </details>
      ) : (
        line
      )}
      {(step.status === "denied" || memory) && agent && (
        <span className="ml-5 flex flex-wrap gap-x-3 text-xs">
          {step.status === "denied" && (
            <a className="text-primary underline" href={`#${routePath({ page: "agents", id: agent.id, tab: "activity", q: "decision=denied" })}`}>
              {t("step.viewAudit")}
            </a>
          )}
          {step.status === "denied" && step.error?.code === "outside_grants" && (
            <a className="text-primary underline" href={`#${routePath({ page: "agents", id: agent.id, tab: "permissions", q: `add=${encodeURIComponent(parent(step.target))}` })}`}>
              {t("step.grantFolder")}
            </a>
          )}
          {memory && (
            <a className="text-primary underline" href={`#${routePath({ page: "agents", id: agent.id, tab: "memory" })}`}>
              {t("step.memoryView")}
            </a>
          )}
        </span>
      )}
    </li>
  );
}

function Preview({ label, text }: { label: string; text: string }) {
  return (
    <div>
      <p className="text-xs text-muted">{label}</p>
      <pre className="max-h-60 overflow-auto whitespace-pre-wrap break-all rounded-sm bg-sunken px-2 py-1 font-mono text-xs">{text}</pre>
    </div>
  );
}

/**
 * The tool calls of a reply, in order (design 5.10.3): one compact line each, an approval card in
 * place of a step that waits (or waited) for one. Not announced to screen readers (M1 §6).
 */
export function ToolSteps({
  steps,
  agent,
  approvals,
  announce,
}: {
  steps: ToolStep[];
  agent?: Agent;
  approvals: Record<string, Approval>;
  announce: (text: string) => void;
}) {
  const t = useT();
  if (!steps.length) return null;
  const name = agent?.name ?? "";
  const card = (s: ToolStep) => (s.approval_id ? approvals[s.approval_id] : undefined);
  const items = steps.map((s) => {
    const a = card(s);
    return a ? (
      <li key={s.call_id}>
        <ApprovalCard key={a.id} approval={a} agent={name} announce={announce} />
      </li>
    ) : (
      <StepLine key={s.call_id} step={s} agent={agent} />
    );
  });
  // Cards stay outside the fold: a pending one must never hide in a closed <details>.
  const plain = steps.filter((s) => !card(s));
  if (plain.length < GROUP_FROM)
    return (
      <ol aria-label={t("chat.steps", { agent: name })} className="flex flex-col gap-1">
        {items}
      </ol>
    );
  const last = plain[plain.length - 1];
  return (
    <div className="flex flex-col gap-1">
      <details>
        <summary className="cursor-pointer text-sm text-muted">{t("chat.steps.group", { count: plain.length })}</summary>
        <ol aria-label={t("chat.steps", { agent: name })} className="mt-1 flex flex-col gap-1">
          {plain.map((s) => (
            <StepLine key={s.call_id} step={s} agent={agent} />
          ))}
        </ol>
      </details>
      <ol className="flex flex-col gap-1">
        {last && <StepLine step={last} agent={agent} />}
        {steps.filter(card).map((s) => {
          const a = card(s);
          return a ? (
            <li key={s.call_id}>
              <ApprovalCard approval={a} agent={name} announce={announce} />
            </li>
          ) : null;
        })}
      </ol>
    </div>
  );
}
