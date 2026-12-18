import { useEffect, useId, useState } from "react";
import * as Menu from "@radix-ui/react-dropdown-menu";
import { Ellipsis, Lock, ShieldCheck, ShieldHalf, ShieldOff, X } from "lucide-react";
import type { Agent, AgentGrants, ApprovalPolicy, GrantsPutParams, IsolationStatus } from "../../api/bindings";
import { asApiError, useCore } from "../../core/core";
import { errorText, useT, type MessageKey, type T } from "../../i18n";
import { cn } from "../../lib/utils";
import { Button } from "../../components/ui/button";
import { Input } from "../../components/ui/field";
import { Badge, Banner, Hint, IconButton, menuItemClass, popoverClass, Skeleton, StatusLabel } from "../../components/ui/misc";

const CONFIRM: [keyof ApprovalPolicy, MessageKey][] = [
  ["delete", "perms.approve.delete"],
  ["write_outside", "perms.approve.writeOutside"],
  ["exec_unlisted", "perms.approve.execUnlisted"],
  ["exec_network", "perms.approve.execNetwork"],
];
const RULE: Record<string, MessageKey> = {
  delete: "perms.rule.delete",
  write_outside: "perms.rule.writeOutside",
  write_protected: "perms.rule.writeProtected",
  exec_unlisted: "perms.rule.exec",
  exec_network: "perms.rule.execNetwork",
  mcp_tool: "perms.rule.mcp",
};

/** The tab as `agent.grants_put` takes it: the default folder is the core's, never sent. */
function paramsOf(g: AgentGrants): GrantsPutParams {
  return {
    agent_id: g.agent_id,
    folders: g.folders.filter((f) => f.origin !== "default").map((f) => ({ path: f.path, read: f.read, write: f.write })),
    exec: { enabled: g.exec.enabled, allow: [...g.exec.allow] },
    confirm: { ...g.confirm },
    keep_rules: g.rules.map((r) => r.id),
  };
}

/** Widening goes through the host's native dialog (C-11); narrowing applies at once. */
function widens(before: GrantsPutParams, after: GrantsPutParams) {
  const folder = after.folders.some((f) => {
    const old = before.folders.find((x) => x.path === f.path);
    return !old || (f.write && !old.write) || (f.read && !old.read);
  });
  const confirmOff = CONFIRM.some(([k]) => after.confirm[k] === false && before.confirm[k] !== false);
  return folder || (after.exec.enabled && !before.exec.enabled) || after.exec.allow.some((p) => !before.exec.allow.includes(p)) || confirmOff;
}

const within = (child: string, parent: string) => child !== parent && child.startsWith(`${parent.replace(/\/$/, "")}/`);

/**
 * Design 5.7 (EST-04): what the agent can touch, at a glance. The whole tab is `inert` while the
 * native dialog is open; a cancelled dialog changes nothing ("Nada mudou.").
 */
export function PermissionsTab({
  agent,
  grants,
  onGrants,
  reload,
  announce,
  q,
}: {
  agent: Agent;
  grants?: AgentGrants;
  onGrants: (g: AgentGrants) => void;
  reload: () => Promise<void>;
  announce: (s: string) => void;
  q?: string;
}) {
  const t = useT();
  const core = useCore();
  const id = useId();
  const prefill = new URLSearchParams(q ?? "").get("add");
  const [confirming, setConfirming] = useState(false);
  const [saving, setSaving] = useState<string>();
  const [error, setError] = useState<ReturnType<typeof asApiError>>();
  const [nativeOnly, setNativeOnly] = useState(false);
  const [pathField, setPathField] = useState<string | undefined>(prefill ?? undefined);
  const [highlight, setHighlight] = useState<string>();
  const [pattern, setPattern] = useState("");
  const [patternError, setPatternError] = useState<string>();
  const readOnly = !!agent.archived_at;

  useEffect(() => {
    if (!highlight) return;
    const timer = setTimeout(() => setHighlight(undefined), 2500);
    return () => clearTimeout(timer);
  }, [highlight]);

  if (!grants)
    return (
      <div aria-hidden className="flex flex-col gap-3">
        {Array.from({ length: 3 }, (_, i) => (
          <Skeleton key={i} className="h-8" />
        ))}
        <Skeleton className="h-24" />
        <Skeleton className="h-24" />
      </div>
    );

  const current = paramsOf(grants);

  async function put(next: GrantsPutParams, key: string) {
    const widening = widens(current, next);
    setError(undefined);
    setSaving(key);
    if (widening) setConfirming(true);
    try {
      onGrants(await core.api.agentGrantsPut(next));
      announce(t("perms.saved"));
      return true;
    } catch (e) {
      const ae = asApiError(e);
      if (ae.code === "confirmation_cancelled") announce(t("perms.cancelled"));
      else {
        if (ae.code === "confirmation_unavailable") setNativeOnly(true);
        setError(ae);
        void reload();
      }
      return false;
    } finally {
      setSaving(undefined);
      setConfirming(false);
    }
  }

  async function addFolder(path: string) {
    const clean = path.trim();
    if (!clean) return;
    if (grants?.folders.some((f) => f.path === clean)) {
      setHighlight(clean);
      announce(t("perms.folder.exists"));
      return;
    }
    // The minimum first: read only (design 5.7.1).
    if (await put({ ...current, folders: [...current.folders, { path: clean, read: true, write: false }] }, clean)) setPathField(undefined);
  }

  async function pick() {
    try {
      const { path } = await core.api.appPickFolder({});
      if (path) await addFolder(path);
    } catch {
      // No native picker (browser, server mode): type the absolute path instead.
      setPathField("");
    }
  }

  const setFolder = (path: string, patch: { read?: boolean; write?: boolean }) => {
    const folders = current.folders.map((f) => {
      if (f.path !== path) return f;
      const next = { ...f, ...patch };
      // Edit implies read; unchecking read unchecks edit (5.7.1).
      if (patch.write) next.read = true;
      if (patch.read === false) next.write = false;
      return next;
    });
    void put({ ...current, folders }, path);
  };

  const addPattern = () => {
    const p = pattern.trim().replace(/\s+/g, " ");
    if (!p || p === "*" || /^\*+$/.test(p)) return setPatternError(t("perms.exec.patternTooBroad"));
    setPatternError(undefined);
    void put({ ...current, exec: { ...current.exec, allow: [...current.exec.allow, p] } }, "pattern").then((ok) => ok && setPattern(""));
  };

  const disabled = (widening: boolean) => readOnly || !!saving || (widening && nativeOnly);
  const iso = grants.isolation;

  return (
    <div inert={confirming || undefined} className="relative flex flex-col gap-8 pb-10">
      {confirming && (
        <p role="status" className="sticky top-12 z-10 rounded-md bg-accent-soft px-3 py-2 text-sm">
          {t("perms.confirming")}
        </p>
      )}
      {error && <Banner tone="danger">{errorText(t, error, { path: error.params.path ?? "" })}</Banner>}
      {nativeOnly && <Banner tone="info" live={false}>{t("perms.nativeOnly")}</Banner>}

      <section className="flex flex-col gap-2" aria-labelledby={`${id}-folders`}>
        <h2 id={`${id}-folders`} className="text-lg font-semibold">
          {t("perms.folders.title")}
        </h2>
        <p className="text-sm text-muted">{t("perms.folders.subtitle")}</p>
        <div className="overflow-x-auto">
          <table className="w-full border-collapse text-sm">
            <caption className="sr-only">{t("perms.folders.caption")}</caption>
            <thead>
              <tr className="text-left text-xs text-muted">
                <th scope="col" className="py-1 pr-3 font-medium">{t("perms.col.folder")}</th>
                <th scope="col" className="py-1 pr-3 font-medium">{t("perms.col.origin")}</th>
                <th scope="col" className="py-1 pr-3 font-medium">{t("perms.col.read")}</th>
                <th scope="col" className="py-1 pr-3 font-medium">{t("perms.col.write")}</th>
                <th scope="col" className="py-1 font-medium">
                  <span className="sr-only">{t("perms.col.actions")}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {grants.folders.map((f) => {
                const own = f.origin === "default";
                const parent = grants.folders.find((p) => p.origin !== "default" && within(f.path, p.path));
                const busy = saving === f.path;
                return (
                  <tr key={f.path} className={cn("border-t border-border align-top", highlight === f.path && "bg-accent-soft")}>
                    <th scope="row" className="max-w-72 py-1.5 pr-3 text-left font-normal">
                      <span title={f.path} className="break-all font-mono">
                        {f.path}
                      </span>
                      {!f.exists && (
                        <span className="block">
                          <StatusLabel status="error" text={t("perms.folder.missing")} />
                        </span>
                      )}
                      {parent && <span className="block text-xs text-muted">{t("perms.folder.nested", { parent: parent.path })}</span>}
                    </th>
                    <td className="py-1.5 pr-3">
                      <Badge>{t(`perms.origin.${f.origin}`)}</Badge>
                    </td>
                    <td className="py-1.5 pr-3">
                      <input
                        type="checkbox"
                        aria-label={t("perms.read.label", { path: f.path })}
                        checked={f.read}
                        disabled={own || disabled(!f.read)}
                        aria-busy={busy || undefined}
                        onChange={(e) => setFolder(f.path, { read: e.target.checked })}
                        className="size-4 accent-primary"
                      />
                    </td>
                    <td className="py-1.5 pr-3">
                      <input
                        type="checkbox"
                        aria-label={t("perms.write.label", { path: f.path })}
                        checked={f.write}
                        disabled={own || disabled(!f.write)}
                        aria-busy={busy || undefined}
                        onChange={(e) => setFolder(f.path, { write: e.target.checked })}
                        className="size-4 accent-primary"
                      />
                    </td>
                    <td className="py-1">
                      {own ? (
                        <Hint text={t("perms.folder.own")}>
                          <span tabIndex={0} className="inline-flex size-7 items-center justify-center text-muted">
                            <Lock aria-hidden className="size-4" />
                            <span className="sr-only">{t("perms.folder.own")}</span>
                          </span>
                        </Hint>
                      ) : (
                        !readOnly && (
                          <Menu.Root>
                            <Menu.Trigger asChild>
                              <IconButton label={t("perms.folder.actions", { path: f.path })}>
                                <Ellipsis aria-hidden />
                              </IconButton>
                            </Menu.Trigger>
                            <Menu.Portal>
                              <Menu.Content align="end" className={popoverClass}>
                                <Menu.Item className={cn(menuItemClass, "text-destructive")} onSelect={() => void put({ ...current, folders: current.folders.filter((x) => x.path !== f.path) }, f.path)}>
                                  {t("perms.folder.remove")}
                                </Menu.Item>
                                {f.exists && (
                                  <Menu.Item className={menuItemClass} onSelect={() => void core.api.appRevealFolder({ path: f.path }).catch((e) => setError(asApiError(e)))}>
                                    {t("perms.folder.reveal")}
                                  </Menu.Item>
                                )}
                              </Menu.Content>
                            </Menu.Portal>
                          </Menu.Root>
                        )
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
        {!readOnly && (
          <div className="flex flex-wrap items-end gap-2">
            {pathField !== undefined ? (
              <form
                className="flex flex-wrap items-end gap-2"
                onSubmit={(e) => {
                  e.preventDefault();
                  void addFolder(pathField);
                }}
              >
                <div className="flex flex-col gap-1">
                  <label htmlFor={`${id}-path`} className="text-sm font-medium">
                    {t("perms.folder.pathLabel")}
                  </label>
                  <Input id={`${id}-path`} value={pathField} onChange={(e) => setPathField(e.target.value)} className="w-80 font-mono" autoFocus={!!prefill} />
                </div>
                <Button type="submit" disabled={disabled(true) || !pathField.trim()}>
                  {t("perms.folder.add")}
                </Button>
              </form>
            ) : (
              <Button disabled={disabled(true)} onClick={() => void pick()}>
                {t("perms.folder.add")}
              </Button>
            )}
          </div>
        )}
      </section>

      <section className="flex flex-col gap-2" aria-labelledby={`${id}-exec`}>
        <h2 id={`${id}-exec`} className="text-lg font-semibold">
          {t("perms.exec.title")}
        </h2>
        <label className="flex items-center gap-2">
          <input
            type="checkbox"
            role="switch"
            checked={grants.exec.enabled}
            disabled={disabled(!grants.exec.enabled)}
            aria-busy={saving === "exec" || undefined}
            onChange={(e) => void put({ ...current, exec: { ...current.exec, enabled: e.target.checked } }, "exec")}
            className="size-4 accent-primary"
          />
          {t("perms.exec.toggle")}
        </label>
        {grants.exec.enabled && (
          <div className="ml-6 flex flex-col gap-3">
            {grants.exec_always_asks ? (
              <p className="text-sm text-muted">{t("perms.exec.alwaysAsks")}</p>
            ) : (
              <div className="flex flex-col gap-1">
                <span className="text-sm font-medium">{t("perms.exec.allowlist")}</span>
                <ul className="flex flex-wrap gap-1">
                  {grants.exec.allow.map((p) => (
                    <li key={p}>
                      <Badge className="inline-flex items-center gap-1 py-0.5 font-mono text-sm text-foreground">
                        {p}
                        {!readOnly && (
                          <button type="button" aria-label={t("perms.exec.removePattern", { pattern: p })} className="rounded-sm hover:bg-sunken" onClick={() => void put({ ...current, exec: { ...current.exec, allow: current.exec.allow.filter((x) => x !== p) } }, "pattern")}>
                            <X aria-hidden className="size-3.5" />
                          </button>
                        )}
                      </Badge>
                    </li>
                  ))}
                </ul>
                {!readOnly && (
                  <form
                    className="flex flex-wrap items-start gap-2"
                    onSubmit={(e) => {
                      e.preventDefault();
                      addPattern();
                    }}
                  >
                    <div className="flex flex-col gap-1">
                      <label htmlFor={`${id}-pattern`} className="sr-only">
                        {t("perms.exec.addPattern")}
                      </label>
                      <Input
                        id={`${id}-pattern`}
                        placeholder={t("perms.exec.addPattern")}
                        value={pattern}
                        aria-invalid={patternError ? true : undefined}
                        aria-describedby={`${id}-pattern-hint${patternError ? ` ${id}-pattern-error` : ""}`}
                        onChange={(e) => setPattern(e.target.value)}
                        className="w-64 font-mono"
                      />
                      {patternError && (
                        <p id={`${id}-pattern-error`} className="text-sm text-destructive">
                          {patternError}
                        </p>
                      )}
                    </div>
                    <Button type="submit" disabled={disabled(true)}>
                      {t("perms.exec.add")}
                    </Button>
                  </form>
                )}
                <p id={`${id}-pattern-hint`} className="text-xs text-muted">
                  {t("perms.exec.allowlistHint")}
                </p>
              </div>
            )}
            <p className="text-sm text-muted">{t("perms.exec.scope")}</p>
            <IsolationLabel status={iso} />
          </div>
        )}
      </section>

      <section className="flex flex-col gap-2" aria-labelledby={`${id}-confirm`}>
        <h2 id={`${id}-confirm`} className="text-lg font-semibold">
          {t("perms.approve.title")}
        </h2>
        <fieldset className="flex flex-col gap-1">
          <legend className="sr-only">{t("perms.approve.title")}</legend>
          {CONFIRM.map(([key, label]) => {
            const on = grants.confirm[key] !== false;
            return (
              <label key={key} className="flex items-center gap-2">
                <input
                  type="checkbox"
                  checked={on}
                  disabled={disabled(on)}
                  aria-busy={saving === key || undefined}
                  onChange={(e) => void put({ ...current, confirm: { ...current.confirm, [key]: e.target.checked } }, key)}
                  className="size-4 accent-primary"
                />
                {t(label)}
              </label>
            );
          })}
        </fieldset>
        <p className="text-sm text-muted">{t("perms.approve.taint")}</p>
        {grants.rules.length > 0 && (
          <div className="mt-2 flex flex-col gap-1">
            <h3 className="text-sm font-medium">{t("perms.approve.rules")}</h3>
            <ul className="flex flex-col gap-1">
              {grants.rules.map((r) => {
                const text = t(RULE[r.action] ?? "perms.rule.mcp", { scope: r.scope });
                return (
                  <li key={r.id} className="flex items-center justify-between gap-2 rounded-md border border-border px-3 py-1.5 text-sm">
                    <span className="break-all">{text}</span>
                    {!readOnly && (
                      <Button size="sm" variant="ghost" aria-label={t("perms.approve.rules.removeLabel", { rule: text })} onClick={() => void put({ ...current, keep_rules: current.keep_rules.filter((x) => x !== r.id) }, r.id)}>
                        {t("perms.approve.rules.remove")}
                      </Button>
                    )}
                  </li>
                );
              })}
            </ul>
          </div>
        )}
      </section>
    </div>
  );
}

/** "Por quê?" text by level and reason (design 5.7.4, plan 4.4). */
function whyText(t: T, s: IsolationStatus) {
  const kernel = s.kernel ?? "?";
  if (s.level === "full") return t("perms.isolation.full.why", { kernel });
  if (s.level === "partial") return t(s.reason === "container" ? "perms.isolation.partial.container" : "perms.isolation.partial.kernel", { kernel });
  return t(s.reason === "windows" ? "perms.isolation.none.windows" : "perms.isolation.none.oldKernel", { kernel });
}

/**
 * Design 5.7.4 `IsolationLabel`: icon + word + one sentence, and "Por quê?" in an inline
 * `<details>` (the text is long). Lists what stays open and what the app's filter closes; never
 * says "completo" with a gap (A-23). Labels, never blocks.
 */
export function IsolationLabel({ status: s }: { status: IsolationStatus }) {
  const t = useT();
  const gap = (code: string) => t(`perms.gap.${code}` as MessageKey);
  const level = s.level === "full" && s.open.some((x) => !s.closed_by_filter.includes(x)) ? "partial" : s.level;
  const Icon = level === "full" ? ShieldCheck : level === "partial" ? ShieldHalf : ShieldOff;
  const open = s.open.filter((x) => !s.closed_by_filter.includes(x));
  return (
    <div className="flex flex-col gap-1 text-sm">
      <p className="flex flex-wrap items-center gap-2">
        <span className="font-medium">{t("perms.isolation.title")}:</span>
        <span className={cn("inline-flex items-center gap-1", level === "full" ? "text-success" : "text-warning")}>
          <Icon aria-hidden className="size-4" />
          {t(level === "full" ? "perms.isolation.full" : level === "partial" ? "perms.isolation.partial" : "perms.isolation.none")}
        </span>
      </p>
      <p className="text-muted">{t(level === "full" ? "perms.isolation.full.short" : level === "partial" ? "perms.isolation.partial.short" : "perms.isolation.none.short")}</p>
      <details>
        <summary className="cursor-pointer text-primary">{t("perms.isolation.why")}</summary>
        <div className="mt-1 flex flex-col gap-1">
          <p>{whyText(t, s)}</p>
          {s.closed_by_filter.includes("unix_sockets") && <p>{t("perms.isolation.filter")}</p>}
          {open.length > 0 && <p>{t("perms.isolation.open", { list: open.map(gap).join(", ") })}</p>}
          {s.closed_by_filter.length > 0 && <p>{t("perms.isolation.closed", { list: s.closed_by_filter.map(gap).join(", ") })}</p>}
        </div>
      </details>
    </div>
  );
}
