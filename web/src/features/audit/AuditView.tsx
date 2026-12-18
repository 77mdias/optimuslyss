import "../../i18n/studio";
import { Fragment, useCallback, useEffect, useId, useRef, useState } from "react";
import { Ban, Check, ChevronRight, CircleAlert, ShieldCheck, UserCheck, UserX } from "lucide-react";
import type { AuditDecision, AuditEntry, AuditFilter, AuditIntegrity, AuditKind, AuditPage } from "../../api/bindings";
import { asApiError, sortAgents, useCore } from "../../core/core";
import { errorText, hasKey, useT, type MessageKey } from "../../i18n";
import { fmtDate, fmtTime, localDay } from "../../lib/format";
import { usePrefs } from "../../lib/prefs";
import { navigate } from "../../lib/router";
import { cn } from "../../lib/utils";
import { Button } from "../../components/ui/button";
import { inputClass } from "../../components/ui/field";
import { Banner, Skeleton, useAnnouncer } from "../../components/ui/misc";
import { AgentAvatar } from "../../components/agent-avatar";

const PERIODS = ["today", "7d", "30d", "all"] as const;
type Period = (typeof PERIODS)[number];
const DECISION_FILTERS: Record<string, AuditDecision[]> = { all: [], denied: ["deny", "denied_by_user"], approvals: ["approved"], errors: ["error"] };
const KINDS: AuditKind[] = ["file", "command", "mcp", "memory", "permissions", "agent", "approval"];
const DECISION_ICON = { allow: Check, deny: Ban, approved: UserCheck, denied_by_user: UserX, error: CircleAlert };
const PAGE = 100;

/** Filters as they live in the URL (`#/settings/audit?decision=denied&kind=file`), so links land filtered. */
export type AuditQuery = { period: Period; decision: string; kind: string; agent: string; text: string };

export function readQuery(q: string | undefined): AuditQuery {
  const p = new URLSearchParams(q ?? "");
  const period = PERIODS.find((x) => x === p.get("period")) ?? "7d";
  const decision = p.get("decision") ?? "all";
  return { period, decision: decision in DECISION_FILTERS ? decision : "all", kind: p.get("kind") ?? "", agent: p.get("agent") ?? "", text: p.get("text") ?? "" };
}

function writeQuery(a: AuditQuery) {
  const p = new URLSearchParams();
  if (a.period !== "7d") p.set("period", a.period);
  if (a.decision !== "all") p.set("decision", a.decision);
  if (a.kind) p.set("kind", a.kind);
  if (a.agent) p.set("agent", a.agent);
  if (a.text) p.set("text", a.text);
  return p.toString() || undefined;
}

function periodFrom(period: Period, now = new Date()) {
  if (period === "all") return null;
  const d = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  if (period === "7d") d.setDate(d.getDate() - 6);
  if (period === "30d") d.setDate(d.getDate() - 29);
  return d.toISOString();
}

/** A long path cut in the middle: `~/projetos/…/componentes` (design 5, paths). */
export function middle(text: string, max = 48) {
  const chars = [...text];
  if (chars.length <= max) return text;
  const tail = Math.floor((max - 1) / 2);
  const head = max - 1 - tail;
  return `${chars.slice(0, head).join("")}…${chars.slice(-tail).join("")}`;
}

const parent = (p: string) => p.replace(/\/[^/]*$/, "") || p;

/** The `audit.query` filter of a URL query; an agent's Activity tab fixes the agent. */
function filterOf(q: string | undefined, agentId: string | undefined): AuditFilter {
  const f = readQuery(q);
  return {
    agent_id: agentId ?? (f.agent || null),
    from: periodFrom(f.period),
    to: null,
    decisions: DECISION_FILTERS[f.decision] ?? [],
    kind: KINDS.find((k) => k === f.kind) ?? null,
    text: [...f.text].length >= 3 ? f.text : null,
  };
}

/**
 * Design 5.9 `AuditView`: one component for the agent's Activity tab (agent fixed, filter hidden)
 * and Settings → Auditoria (all agents). Filters live in the URL; pages by cursor ("Carregar mais");
 * integrity is checked on demand (it reads the whole log).
 */
export function AuditView({ agentId, q, onQuery }: { agentId?: string; q?: string; onQuery: (q: string | undefined) => void }) {
  const t = useT();
  const { lang } = usePrefs();
  const core = useCore();
  const query = readQuery(q);
  const [text, setText] = useState(query.text);
  const [page, setPage] = useState<AuditPage>();
  const [error, setError] = useState<ReturnType<typeof asApiError>>();
  const [more, setMore] = useState(false);
  const [open, setOpen] = useState<number>();
  const [integrity, setIntegrity] = useState<AuditIntegrity>();
  const [verifying, setVerifying] = useState(false);
  const [statusRef, announce] = useAnnouncer();
  const searchId = useId();
  const searchRef = useRef<HTMLInputElement>(null);
  const filter = () => filterOf(q, agentId);

  const load = useCallback(async () => {
    try {
      setPage(await core.api.auditQuery({ filter: filterOf(q, agentId), cursor: null, limit: PAGE }));
      setError(undefined);
    } catch (e) {
      setError(asApiError(e));
    }
  }, [core.api, q, agentId]);

  useEffect(() => {
    const timer = setTimeout(() => void load(), 0);
    return () => clearTimeout(timer);
  }, [load]);

  // Search from 3 letters, 300 ms after the last key (design 5.9).
  useEffect(() => {
    if (text === query.text) return;
    if (text && [...text].length < 3) return;
    const timer = setTimeout(() => onQuery(writeQuery({ ...query, text })), 300);
    return () => clearTimeout(timer);
  }, [text, query, onQuery]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        searchRef.current?.focus();
      }
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, []);

  const set = (patch: Partial<AuditQuery>) => onQuery(writeQuery({ ...query, ...patch }));

  async function loadMore() {
    if (!page?.next_cursor) return;
    setMore(true);
    try {
      const next = await core.api.auditQuery({ filter: filter(), cursor: page.next_cursor, limit: PAGE });
      setPage({ ...next, entries: [...page.entries, ...next.entries] });
    } finally {
      setMore(false);
    }
  }

  async function verify() {
    setVerifying(true);
    try {
      setIntegrity(await core.api.auditVerify({}));
    } catch (e) {
      setError(asApiError(e));
    } finally {
      setVerifying(false);
    }
  }

  async function exportLog() {
    try {
      const r = await core.api.auditExport({ filter: filter() });
      announce(t("audit.exported", { count: r.count }));
    } catch (e) {
      const ae = asApiError(e);
      if (ae.code !== "confirmation_cancelled") setError(ae);
    }
  }

  const agents = sortAgents(core.agents ?? [], lang);
  const agentName = (e: AuditEntry) => {
    if (e.actor === "owner") return { label: t("common.you") };
    if (e.actor === "app") return { label: t("common.app") };
    const a = core.agents?.find((x) => x.id === (e.agent_id ?? e.actor.replace(/^agent:/, "")));
    return { label: a?.name ?? e.actor, agent: a };
  };
  const filtered = query.decision !== "all" || !!query.kind || !!query.agent || !!query.text || query.period !== "7d";

  // Day groups, newest first (design 5.9: "Hoje", "Ontem", "12 dez").
  const days: [string, AuditEntry[]][] = [];
  for (const e of page?.entries ?? []) {
    const day = localDay(new Date(e.at));
    const last = days[days.length - 1];
    if (last && last[0] === day) last[1].push(e);
    else days.push([day, [e]]);
  }
  const now = new Date();
  const today = localDay(now);
  const yesterday = localDay(new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1));
  const dayLabel = (d: string) => (d === today ? t("audit.day.today") : d === yesterday ? t("audit.day.yesterday") : fmtDate(d, lang, { day: "numeric", month: "short" }));

  return (
    <div className="flex flex-col gap-4">
      <div role="group" aria-label={t("audit.filters")} className="flex flex-wrap items-end gap-3">
        <fieldset className="flex flex-col gap-1">
          <legend className="text-sm font-medium">{t("audit.period")}</legend>
          <div className="flex overflow-hidden rounded-md border border-border-strong">
            {PERIODS.map((p) => (
              <label key={p} className={cn("flex h-control cursor-pointer items-center px-3 text-sm has-[:checked]:bg-accent-soft has-[:checked]:font-medium has-[:focus-visible]:outline has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-ring")}>
                <input type="radio" name={`${searchId}-period`} value={p} checked={query.period === p} onChange={() => set({ period: p })} className="sr-only" />
                {t(`audit.period.${p}`)}
              </label>
            ))}
          </div>
        </fieldset>
        <Select label={t("audit.filter.decision")} value={query.decision} onChange={(v) => set({ decision: v })} options={Object.keys(DECISION_FILTERS).map((k) => [k, t(`audit.filter.decision.${k}` as MessageKey)])} />
        <Select label={t("audit.filter.kind")} value={query.kind} onChange={(v) => set({ kind: v })} options={[["", t("audit.filter.kind.all")], ...KINDS.map((k): [string, string] => [k, t(`audit.filter.kind.${k}`)])]} />
        {!agentId && (
          <Select
            label={t("audit.filter.agent")}
            value={query.agent}
            onChange={(v) => set({ agent: v })}
            options={[["", t("audit.filter.agent.all")], ...[...agents.filter((a) => !a.archived_at), ...agents.filter((a) => a.archived_at)].map((a): [string, string] => [a.id, a.archived_at ? `${a.name} (${t("common.archived")})` : a.name])]}
          />
        )}
        <div className="flex min-w-48 flex-1 flex-col gap-1">
          <label htmlFor={searchId} className="text-sm font-medium">
            {t("audit.filter.search")}
          </label>
          <input ref={searchRef} id={searchId} type="search" value={text} onChange={(e) => setText(e.target.value)} className={inputClass} />
        </div>
        <Button onClick={() => void exportLog()}>{t("audit.export")}</Button>
      </div>

      {error && (
        <Banner tone="danger" actions={<Button size="sm" onClick={() => void load()}>{t("common.retry")}</Button>}>
          {errorText(t, error)}
        </Banner>
      )}
      {integrity && !integrity.ok && <Banner tone="danger">{t("audit.integrity.broken", { seq: integrity.first_bad_seq ?? 0 })}</Banner>}

      {!page && !error ? (
        <div className="flex flex-col gap-2" aria-hidden>
          {Array.from({ length: 6 }, (_, i) => (
            <Skeleton key={i} className="h-8" />
          ))}
        </div>
      ) : page && page.entries.length === 0 ? (
        filtered ? (
          <div className="flex flex-col items-start gap-2">
            <p className="text-muted">{t("audit.emptyFiltered")}</p>
            <Button
              size="sm"
              onClick={() => {
                setText("");
                onQuery(undefined);
              }}
            >
              {t("audit.clear")}
            </Button>
          </div>
        ) : (
          <p className="text-muted">{t("audit.empty")}</p>
        )
      ) : page ? (
        <table className="audit-table w-full border-collapse text-sm">
          <caption className="sr-only">{t("audit.caption")}</caption>
          <thead>
            <tr className="text-left text-xs text-muted">
              <th scope="col" className="py-1 pr-3 font-medium">{t("audit.col.when")}</th>
              <th scope="col" className="py-1 pr-3 font-medium">{t("audit.col.who")}</th>
              <th scope="col" className="py-1 pr-3 font-medium">{t("audit.col.action")}</th>
              <th scope="col" className="py-1 pr-3 font-medium">{t("audit.col.resource")}</th>
              <th scope="col" className="py-1 font-medium">{t("audit.col.decision")}</th>
            </tr>
          </thead>
          {days.map(([day, entries]) => (
            <tbody key={day}>
              <tr>
                <th scope="rowgroup" colSpan={5} className="border-t border-border pb-1 pt-3 text-left text-xs font-medium uppercase text-muted">
                  {dayLabel(day)}
                </th>
              </tr>
              {entries.map((e) => {
                const who = agentName(e);
                const actionKey = `audit.action.${e.action}`;
                const action = hasKey(actionKey) ? t(actionKey) : undefined;
                const Icon = DECISION_ICON[e.decision];
                const expanded = open === e.seq;
                const time = fmtTime(e.at, lang);
                const reasonKey = e.reason ? `audit.reason.${e.reason}` : "";
                return (
                  <Fragment key={e.seq}>
                    <tr className="audit-row border-t border-border align-top hover:bg-sunken" onClick={() => setOpen(expanded ? undefined : e.seq)}>
                      <td className="py-1.5 pr-3">
                        <button
                          type="button"
                          aria-expanded={expanded}
                          aria-label={t("audit.row.expand", { action: action ?? e.action, time })}
                          onClick={(ev) => {
                            ev.stopPropagation();
                            setOpen(expanded ? undefined : e.seq);
                          }}
                          className="tabular inline-flex items-center gap-1 rounded-sm"
                        >
                          <ChevronRight aria-hidden className={cn("size-3.5 text-muted", expanded && "rotate-90")} />
                          {time}
                        </button>
                      </td>
                      <td className="py-1.5 pr-3">
                        <span className="inline-flex items-center gap-1.5">
                          {who.agent && <AgentAvatar agent={who.agent} size={20} />}
                          {who.label}
                        </span>
                      </td>
                      <td className="py-1.5 pr-3">{action ?? <code className="font-mono">{e.action}</code>}</td>
                      <td className="max-w-64 py-1.5 pr-3">
                        <span title={e.resource} className="break-all font-mono text-xs">
                          {middle(e.resource)}
                        </span>
                      </td>
                      <td className="py-1.5">
                        <span className={cn("inline-flex items-center gap-1", e.decision === "deny" && "text-muted", e.decision === "error" && "text-destructive")}>
                          <Icon aria-hidden className="size-4 shrink-0" />
                          {t(`audit.decision.${e.decision}`)}
                        </span>
                      </td>
                    </tr>
                    {expanded && (
                      <tr className="audit-detail">
                        <td colSpan={5} className="pb-3 pl-6">
                          <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
                            {e.reason && (
                              <>
                                <dt className="text-muted">{t("audit.reason")}</dt>
                                <dd>{hasKey(reasonKey) ? t(reasonKey as MessageKey) : <code className="font-mono">{e.reason}</code>}</dd>
                              </>
                            )}
                            <dt className="text-muted">{t("audit.exactTime")}</dt>
                            <dd className="tabular">{new Intl.DateTimeFormat(lang, { dateStyle: "short", timeStyle: "long" }).format(new Date(e.at))}</dd>
                            <dt className="text-muted">{t("audit.record")}</dt>
                            <dd className="tabular">#{e.seq}</dd>
                            <dt className="text-muted">{t("audit.col.resource")}</dt>
                            <dd className="break-all font-mono text-xs">{e.resource}</dd>
                            {e.detail && (
                              <>
                                <dt className="text-muted">{t("audit.detail")}</dt>
                                <dd className="break-all font-mono text-xs">{e.detail}</dd>
                              </>
                            )}
                          </dl>
                          <div className="mt-2 flex flex-wrap gap-2">
                            {e.thread_id && (
                              <Button size="sm" onClick={() => e.thread_id && navigate({ page: "chat", id: e.thread_id })}>
                                {t("audit.viewChat")}
                              </Button>
                            )}
                            {e.decision === "deny" && e.reason === "outside_grants" && e.agent_id && (
                              <Button size="sm" onClick={() => e.agent_id && navigate({ page: "agents", id: e.agent_id, tab: "permissions", q: `add=${encodeURIComponent(parent(e.resource))}` })}>
                                {t("audit.grantFolder")}
                              </Button>
                            )}
                          </div>
                        </td>
                      </tr>
                    )}
                  </Fragment>
                );
              })}
            </tbody>
          ))}
        </table>
      ) : null}

      {page?.next_cursor && (
        <Button className="self-center" loading={more} onClick={() => void loadMore()}>
          {t("common.loadMore")}
        </Button>
      )}

      <div className="flex flex-wrap items-center gap-x-3 gap-y-2 text-sm text-muted">
        {page && <span>{t("audit.retention", { days: page.retention_days })}</span>}
        {integrity?.ok && (
          <span className="inline-flex items-center gap-1 text-foreground">
            <ShieldCheck aria-hidden className="size-4 text-success" />
            {t("audit.integrity.ok", { count: integrity.checked })}
          </span>
        )}
        <Button size="sm" variant="ghost" loading={verifying} onClick={() => void verify()}>
          {t("audit.verify")}
        </Button>
      </div>
      <div ref={statusRef} role="status" className="sr-only" />
    </div>
  );
}

function Select({ label, value, onChange, options }: { label: string; value: string; onChange: (v: string) => void; options: [string, string][] }) {
  const id = useId();
  return (
    <div className="flex flex-col gap-1">
      <label htmlFor={id} className="text-sm font-medium">
        {label}
      </label>
      <select id={id} value={value} onChange={(e) => onChange(e.target.value)} className={cn(inputClass, "w-auto")}>
        {options.map(([v, l]) => (
          <option key={v} value={v}>
            {l}
          </option>
        ))}
      </select>
    </div>
  );
}
