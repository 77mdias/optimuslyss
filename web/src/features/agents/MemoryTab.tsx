import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from "react";
import * as Pop from "@radix-ui/react-popover";
import * as Menu from "@radix-ui/react-dropdown-menu";
import { CircleHelp, Ellipsis, EyeOff, Lock, Pin, Plus } from "lucide-react";
import type { Agent, Memory, MemoryHit, MemoryStats, MemoryTier, TextRange } from "../../api/bindings";
import { asApiError, useCore, useCoreEvent } from "../../core/core";
import { errorText, useT } from "../../i18n";
import { fmtDate } from "../../lib/format";
import { usePrefs } from "../../lib/prefs";
import { cn } from "../../lib/utils";
import { Button } from "../../components/ui/button";
import { Input, inputClass } from "../../components/ui/field";
import { Banner, IconButton, menuItemClass, popoverClass, Skeleton } from "../../components/ui/misc";

const UNDO_MS = 10_000;
const BODY_MAX = 1000;
const PAGE = 50;

/** Text with the matched ranges in `<mark>` (UTF-16 ranges, C-8). */
function marked(body: string, marks: TextRange[]): ReactNode[] {
  const out: ReactNode[] = [];
  let at = 0;
  for (const [i, m] of marks.entries()) {
    if (m.start < at) continue;
    out.push(body.slice(at, m.start), <mark key={i} className="rounded-sm bg-accent-soft text-foreground">{body.slice(m.start, m.end)}</mark>);
    at = m.end;
  }
  out.push(body.slice(at));
  return out;
}

/**
 * Design 5.6 (EST-03): what the agent remembers, why core memories always count and searchable
 * ones do not, and how to fix them. Deleting waits 10 s for "Desfazer" before it reaches the core
 * (C-7: the core deletes for good); the wait pauses while "Desfazer" has focus or the pointer.
 */
export function MemoryTab({ agent, announce }: { agent: Agent; announce: (s: string) => void }) {
  const t = useT();
  const core = useCore();
  const searchId = useId();
  const searchRef = useRef<HTMLInputElement>(null);
  const [coreList, setCoreList] = useState<Memory[]>();
  const [recall, setRecall] = useState<Memory[]>([]);
  const [cursor, setCursor] = useState<string | null>(null);
  const [stats, setStats] = useState<MemoryStats>();
  const [error, setError] = useState<ReturnType<typeof asApiError>>();
  const [creating, setCreating] = useState(false);
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<{ query: string; hits: MemoryHit[]; next: string | null }>();
  const [deleted, setDeleted] = useState<{ memory: Memory; next?: string }>();
  const [changed, setChanged] = useState<Set<string>>(new Set());
  const readOnly = !!agent.archived_at;
  const deletedRef = useRef(deleted);
  useEffect(() => {
    deletedRef.current = deleted;
  });

  const load = useCallback(async () => {
    try {
      const [c, r] = await Promise.all([
        core.api.memoryList({ agent_id: agent.id, tier: "core", cursor: null, limit: null }),
        core.api.memoryList({ agent_id: agent.id, tier: "recall", cursor: null, limit: PAGE }),
      ]);
      setCoreList(c.memories);
      setRecall(r.memories);
      setCursor(r.next_cursor);
      setStats(r.stats);
      setError(undefined);
    } catch (e) {
      setError(asApiError(e));
    }
  }, [core.api, agent.id]);

  useEffect(() => {
    const timer = setTimeout(() => void load(), 0);
    return () => clearTimeout(timer);
  }, [load]);

  // The agent changed a memory while the screen is open (C-9): the row updates in place.
  useCoreEvent((e) => {
    if (e.data.kind !== "memory_changed" || e.data.agent_id !== agent.id) return;
    const id = e.data.memory_id;
    setChanged((s) => new Set(s).add(id));
    void load();
  });

  // Search from 2 letters, 200 ms after the last key; the agent's own search (FTS5, C-8).
  useEffect(() => {
    const q = query.trim();
    if ([...q].length < 2) {
      const timer = setTimeout(() => setHits(undefined), 0);
      return () => clearTimeout(timer);
    }
    const timer = setTimeout(() => {
      core.api.memorySearch({ agent_id: agent.id, query: q, cursor: null, limit: PAGE }).then(
        (r) => setHits({ query: q, hits: r.hits, next: r.next_cursor }),
        (e) => setError(asApiError(e)),
      );
    }, 200);
    return () => clearTimeout(timer);
  }, [query, core.api, agent.id]);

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

  // Leaving the screen sends a pending delete right away (C-7).
  useEffect(
    () => () => {
      const d = deletedRef.current;
      if (d) void core.api.memoryDelete({ memory_id: d.memory.id }).catch(() => {});
    },
    [core.api],
  );

  async function run<T>(p: Promise<T>) {
    try {
      const r = await p;
      setError(undefined);
      return r;
    } catch (e) {
      setError(asApiError(e));
      throw e;
    }
  }

  async function update(m: Memory, patch: Partial<Pick<Memory, "body" | "tier" | "user_locked">>) {
    await run(core.api.memoryUpdate({ memory_id: m.id, body: patch.body ?? m.body, tier: patch.tier ?? m.tier, user_locked: patch.user_locked ?? m.user_locked }));
    setChanged((s) => {
      const n = new Set(s);
      n.delete(m.id);
      return n;
    });
    await load();
  }

  async function move(m: Memory, tier: MemoryTier) {
    await update(m, { tier });
    announce(t(tier === "core" ? "a11y.memory.movedCore" : "a11y.memory.movedRecall"));
    setTimeout(() => document.querySelector<HTMLElement>(`[data-memory="${CSS.escape(m.id)}"] [data-memory-menu]`)?.focus(), 0);
  }

  function remove(m: Memory) {
    const prev = deletedRef.current;
    if (prev) void core.api.memoryDelete({ memory_id: prev.memory.id }).catch(() => {});
    const list = m.tier === "core" ? (coreList ?? []) : recall;
    const at = list.findIndex((x) => x.id === m.id);
    setDeleted({ memory: m, next: (list[at + 1] ?? list[at - 1])?.id });
    setTimeout(() => document.getElementById(`${searchId}-undo`)?.focus(), 0);
  }

  async function commitDelete() {
    const d = deletedRef.current;
    if (!d) return;
    setDeleted(undefined);
    await core.api.memoryDelete({ memory_id: d.memory.id }).catch(() => {});
    await load();
    setTimeout(() => document.querySelector<HTMLElement>(`[data-memory="${CSS.escape(d.next ?? "")}"] [data-memory-edit], [data-memory="${CSS.escape(d.next ?? "")}"] [data-memory-menu]`)?.focus(), 0);
  }

  async function budget(value: number) {
    await run(
      core.api.agentUpdate({
        agent_id: agent.id,
        name: agent.name,
        role: agent.role,
        description: agent.description,
        icon: agent.icon,
        model: agent.model,
        reasoning: agent.reasoning,
        memory_budget_tokens: value,
      }),
    );
    await core.reloadAgents();
    await load();
  }

  if (error && !coreList)
    return (
      <Banner tone="danger" actions={<Button size="sm" onClick={() => void load()}>{t("common.retry")}</Button>}>
        {errorText(t, error)}
      </Banner>
    );

  const hidden = deleted?.memory.id;
  const item = (m: Memory, marks?: TextRange[]) =>
    m.id === hidden ? (
      <UndoRow key={m.id} id={`${searchId}-undo`} onUndo={() => setDeleted(undefined)} onExpire={() => void commitDelete()} />
    ) : (
      <MemoryItem
        key={m.id}
        memory={m}
        marks={marks}
        readOnly={readOnly}
        changedByAgent={changed.has(m.id)}
        onSave={(body) => update(m, { body, user_locked: true }).then(() => announce(t("a11y.memory.saved")))}
        onMove={(tier) => void move(m, tier)}
        onLock={(user_locked) => void update(m, { user_locked })}
        onDelete={() => remove(m)}
      />
    );

  const over = stats ? stats.core_tokens - stats.core_budget_tokens : 0;
  const sectionClass = "flex flex-col gap-2";

  return (
    <div className="flex flex-col gap-6 pb-10">
      <p className="flex items-center gap-2 text-sm">
        <Lock aria-hidden className="size-4 shrink-0 text-muted" />
        {t("memory.isolation", { agent: agent.name })}
      </p>
      {error && <Banner tone="danger">{errorText(t, error)}</Banner>}

      <section aria-labelledby={`${searchId}-core`} className={sectionClass}>
        <div className="flex flex-wrap items-start justify-between gap-2">
          <div>
            <h2 id={`${searchId}-core`} className="flex items-center gap-1 text-lg font-semibold">
              {t("memory.core.title")}
              <MemoryHelp />
            </h2>
            <p className="text-sm text-muted">{t("memory.core.subtitle")}</p>
          </div>
          {stats && <BudgetMeter stats={stats} readOnly={readOnly} onChange={(v) => void budget(v)} />}
        </div>
        {over > 0 && <Banner tone="warning" live={false}>{t("memory.core.over", { over })}</Banner>}
        {!coreList ? (
          <ListSkeleton />
        ) : coreList.length === 0 ? (
          <p className="text-muted">{t("memory.core.empty")}</p>
        ) : (
          <ul aria-labelledby={`${searchId}-core`} className="divide-y divide-border rounded-md border border-border">
            {coreList.map((m) => item(m))}
          </ul>
        )}
      </section>

      <section aria-labelledby={`${searchId}-recall`} className={sectionClass}>
        <div className="flex flex-wrap items-end justify-between gap-2">
          <div>
            <h2 id={`${searchId}-recall`} className="text-lg font-semibold">
              {t("memory.recall.title", { count: stats?.recall_count ?? recall.length })}
            </h2>
            <p className="text-sm text-muted">{t("memory.recall.subtitle")}</p>
          </div>
          <div className="w-64">
            <label htmlFor={searchId} className="sr-only">
              {t("memory.search")}
            </label>
            <Input ref={searchRef} id={searchId} type="search" placeholder={t("memory.search")} value={query} onChange={(e) => setQuery(e.target.value)} />
          </div>
        </div>
        <p role="status" className="sr-only">
          {hits ? t("memory.search.count", { count: hits.hits.length }) : ""}
        </p>
        {creating && (
          <NewMemory
            onCancel={() => setCreating(false)}
            onSave={async (body, tier) => {
              await run(core.api.memoryCreate({ agent_id: agent.id, body, tier }));
              setCreating(false);
              announce(t("a11y.memory.saved"));
              await load();
            }}
          />
        )}
        {hits ? (
          hits.hits.length === 0 ? (
            <p className="text-muted">{t("memory.search.none", { query: hits.query })}</p>
          ) : (
            <ul aria-labelledby={`${searchId}-recall`} className="divide-y divide-border rounded-md border border-border">
              {hits.hits.map((h) => item(h.memory, h.marks))}
            </ul>
          )
        ) : !coreList ? (
          <ListSkeleton />
        ) : recall.length === 0 ? (
          <p className="text-muted">{t("memory.recall.empty")}</p>
        ) : (
          <ul aria-labelledby={`${searchId}-recall`} className="divide-y divide-border rounded-md border border-border">
            {recall.map((m) => item(m))}
          </ul>
        )}
        {!hits && cursor && (
          <Button
            className="self-center"
            onClick={() =>
              void core.api.memoryList({ agent_id: agent.id, tier: "recall", cursor, limit: PAGE }).then((r) => {
                setRecall((x) => [...x, ...r.memories]);
                setCursor(r.next_cursor);
              })
            }
          >
            {t("common.loadMore")}
          </Button>
        )}
        {!readOnly && !creating && (
          <Button className="self-end" onClick={() => setCreating(true)}>
            <Plus aria-hidden />
            {t("memory.new")}
          </Button>
        )}
      </section>
    </div>
  );
}

function ListSkeleton() {
  return (
    <div aria-hidden className="flex flex-col gap-2">
      {Array.from({ length: 3 }, (_, i) => (
        <Skeleton key={i} className="h-12" />
      ))}
    </div>
  );
}

function MemoryHelp() {
  const t = useT();
  return (
    <Pop.Root>
      <Pop.Trigger asChild>
        <IconButton label={t("memory.help.label")}>
          <CircleHelp aria-hidden />
        </IconButton>
      </Pop.Trigger>
      <Pop.Portal>
        <Pop.Content sideOffset={4} className={cn(popoverClass, "flex w-80 flex-col gap-2 p-3 text-sm")}>
          <p className="font-semibold">{t("memory.help.title")}</p>
          <p>{t("memory.help.core")}</p>
          <p>{t("memory.help.recall")}</p>
          <p className="text-muted">{t("memory.help.who")}</p>
        </Pop.Content>
      </Pop.Portal>
    </Pop.Root>
  );
}

/** Design 5.6 `BudgetMeter`: text plus a thin bar (hidden from readers); the part over the limit is striped. */
function BudgetMeter({ stats, readOnly, onChange }: { stats: MemoryStats; readOnly: boolean; onChange: (v: number) => void }) {
  const t = useT();
  const { lang } = usePrefs();
  const id = useId();
  const [value, setValue] = useState(stats.core_budget_tokens);
  const total = Math.max(stats.core_tokens, stats.core_budget_tokens) || 1;
  const fit = Math.min(stats.core_tokens, stats.core_budget_tokens);
  const n = (x: number) => new Intl.NumberFormat(lang).format(x);
  return (
    <div className="flex w-56 flex-col items-end gap-1">
      <span className="tabular text-sm">{t("memory.core.budget", { used: n(stats.core_tokens), budget: n(stats.core_budget_tokens) })}</span>
      <div aria-hidden className="flex h-1 w-full overflow-hidden rounded-full bg-sunken">
        <span className="bg-primary" style={{ width: `${(fit / total) * 100}%` }} />
        {stats.core_tokens > stats.core_budget_tokens && <span className="budget-over" style={{ width: `${((stats.core_tokens - stats.core_budget_tokens) / total) * 100}%` }} />}
      </div>
      {!readOnly && (
        <Pop.Root>
          <Pop.Trigger asChild>
            <Button variant="link" size="sm" className="text-xs">
              {t("memory.core.budget.edit")}
            </Button>
          </Pop.Trigger>
          <Pop.Portal>
            <Pop.Content sideOffset={4} align="end" className={cn(popoverClass, "flex w-64 flex-col gap-2 p-3")}>
              <form
                className="flex flex-col gap-2"
                onSubmit={(e) => {
                  e.preventDefault();
                  onChange(Math.min(8000, Math.max(200, Math.round(value / 100) * 100)));
                }}
              >
                <label htmlFor={id} className="text-sm font-medium">
                  {t("memory.core.budget.label")}
                </label>
                <input id={id} type="number" min={200} max={8000} step={100} value={value} onChange={(e) => setValue(Number(e.target.value))} className={inputClass} />
                <Pop.Close asChild>
                  <Button type="submit" size="sm" variant="primary" className="self-end">
                    {t("common.save")}
                  </Button>
                </Pop.Close>
              </form>
            </Pop.Content>
          </Pop.Portal>
        </Pop.Root>
      )}
    </div>
  );
}

function UndoRow({ id, onUndo, onExpire }: { id: string; onUndo: () => void; onExpire: () => void }) {
  const t = useT();
  const [paused, setPaused] = useState(false);
  const left = useRef(UNDO_MS);
  const expire = useRef(onExpire);
  useEffect(() => {
    expire.current = onExpire;
  });
  // The 10 s pause while "Desfazer" has focus or the pointer is over the row (WCAG 2.2.1).
  useEffect(() => {
    if (paused) return;
    const started = Date.now();
    const timer = setTimeout(() => expire.current(), left.current);
    return () => {
      clearTimeout(timer);
      left.current -= Date.now() - started;
    };
  }, [paused]);
  return (
    <li className="anim-fade flex items-center justify-between gap-2 px-3 py-2" onMouseEnter={() => setPaused(true)} onMouseLeave={() => setPaused(false)}>
      <span className="text-muted">{t("memory.deleted")}</span>
      <Button id={id} size="sm" onFocus={() => setPaused(true)} onBlur={() => setPaused(false)} onClick={onUndo}>
        {t("memory.undo")}
      </Button>
    </li>
  );
}

function MemoryItem({
  memory: m,
  marks,
  readOnly,
  changedByAgent,
  onSave,
  onMove,
  onLock,
  onDelete,
}: {
  memory: Memory;
  marks?: TextRange[];
  readOnly: boolean;
  changedByAgent: boolean;
  onSave: (body: string) => Promise<void>;
  onMove: (tier: MemoryTier) => void;
  onLock: (locked: boolean) => void;
  onDelete: () => void;
}) {
  const t = useT();
  const { lang } = usePrefs();
  const [editing, setEditing] = useState<{ body: string; since: string }>();
  const [saving, setSaving] = useState(false);
  const editRef = useRef<HTMLButtonElement>(null);
  const long = m.body.split("\n").length > 4 || m.body.length > 320;
  const meta = [
    t(m.author === "user" ? "memory.author.user" : "memory.author.agent"),
    fmtDate(m.updated_at, lang, { day: "numeric", month: "short" }),
    ...(m.updated_at !== m.created_at ? [t("memory.edited")] : []),
    ...(m.tainted ? [t("memory.tainted")] : []),
  ];

  if (editing) {
    const count = [...editing.body].length;
    const save = async () => {
      if (!editing.body.trim() || count > BODY_MAX) return;
      setSaving(true);
      try {
        await onSave(editing.body.trim());
        setEditing(undefined);
        setTimeout(() => editRef.current?.focus(), 0);
      } catch {
        // The tab shows the error; the text stays in the field.
      } finally {
        setSaving(false);
      }
    };
    return (
      <li data-memory={m.id} className="flex flex-col gap-2 px-3 py-2">
        <MemoryEditor
          body={editing.body}
          onBody={(body) => setEditing({ ...editing, body })}
          onSave={() => void save()}
          onCancel={() => {
            setEditing(undefined);
            setTimeout(() => editRef.current?.focus(), 0);
          }}
          saving={saving}
          hint={m.author === "agent" && !m.user_locked ? t("memory.edit.locksHint") : undefined}
          warning={changedByAgent && m.updated_at !== editing.since ? t("memory.changedWhileEditing") : undefined}
        />
      </li>
    );
  }

  return (
    <li data-memory={m.id} className="flex flex-col gap-1 px-3 py-2">
      {long ? (
        <details>
          <summary className="cursor-pointer list-none">
            <span className="line-clamp-4 whitespace-pre-wrap">{marks ? marked(m.body, marks) : m.body}</span>
            <span className="text-sm text-primary">{t("memory.showAll")}</span>
          </summary>
          <p className="whitespace-pre-wrap">{m.body}</p>
        </details>
      ) : (
        <p className="whitespace-pre-wrap">{marks ? marked(m.body, marks) : m.body}</p>
      )}
      <div className="flex flex-wrap items-center gap-x-2 text-xs text-muted">
        <span>{meta[0]}</span>
        {m.user_locked && (
          <span className="inline-flex items-center gap-1">
            · <Pin aria-hidden className="size-3" />
            {t("memory.locked")}
          </span>
        )}
        {meta.slice(1).map((x) => (
          <span key={x}>· {x}</span>
        ))}
        {m.excluded && (
          <span className="inline-flex items-center gap-1 text-warning">
            · <EyeOff aria-hidden className="size-3" />
            {t("memory.core.excluded")}
          </span>
        )}
        {!readOnly && (
          <span className="ml-auto flex items-center gap-1">
            <Button ref={editRef} data-memory-edit size="sm" variant="ghost" onClick={() => setEditing({ body: m.body, since: m.updated_at })}>
              {t("memory.edit")}
            </Button>
            <Menu.Root>
              <Menu.Trigger asChild>
                <IconButton data-memory-menu label={t("memory.menu.label")}>
                  <Ellipsis aria-hidden />
                </IconButton>
              </Menu.Trigger>
              <Menu.Portal>
                <Menu.Content align="end" className={popoverClass}>
                  <Menu.Item className={menuItemClass} onSelect={() => onMove(m.tier === "core" ? "recall" : "core")}>
                    {t(m.tier === "core" ? "memory.menu.makeRecall" : "memory.menu.makeCore")}
                  </Menu.Item>
                  <Menu.Item className={menuItemClass} onSelect={() => onLock(!m.user_locked)}>
                    {t(m.user_locked ? "memory.menu.unlock" : "memory.menu.lock")}
                  </Menu.Item>
                  <Menu.Item className={cn(menuItemClass, "text-destructive")} onSelect={onDelete}>
                    {t("memory.menu.delete")}
                  </Menu.Item>
                </Menu.Content>
              </Menu.Portal>
            </Menu.Root>
          </span>
        )}
      </div>
    </li>
  );
}

function MemoryEditor({
  body,
  onBody,
  onSave,
  onCancel,
  saving,
  hint,
  warning,
  extra,
}: {
  body: string;
  onBody: (b: string) => void;
  onSave: () => void;
  onCancel: () => void;
  saving: boolean;
  hint?: string;
  warning?: string;
  extra?: ReactNode;
}) {
  const t = useT();
  const id = useId();
  const count = [...body].length;
  return (
    <>
      <label htmlFor={id} className="sr-only">
        {t("memory.edit.label")}
      </label>
      <textarea
        id={id}
        autoFocus
        rows={3}
        value={body}
        aria-describedby={hint ? `${id}-hint` : undefined}
        aria-invalid={count > BODY_MAX || undefined}
        onChange={(e) => onBody(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
            e.preventDefault();
            onSave();
          } else if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            onCancel();
          }
        }}
        className={cn(inputClass, "h-auto py-1.5")}
      />
      {hint && (
        <p id={`${id}-hint`} className="text-xs text-muted">
          {hint}
        </p>
      )}
      {warning && <p className="text-xs text-warning">{warning}</p>}
      {extra}
      <div className="flex items-center justify-end gap-2">
        <span aria-live={count >= BODY_MAX * 0.9 ? "polite" : "off"} className={cn("tabular mr-auto text-xs text-muted", count > BODY_MAX && "text-destructive")}>
          {count >= 900 ? t("memory.edit.count", { n: count }) : ""}
        </span>
        <Button size="sm" onClick={onCancel}>
          {t("common.cancel")}
        </Button>
        <Button size="sm" variant="primary" loading={saving} disabled={!body.trim() || count > BODY_MAX} onClick={onSave}>
          {t("common.save")}
        </Button>
      </div>
    </>
  );
}

function NewMemory({ onSave, onCancel }: { onSave: (body: string, tier: MemoryTier) => Promise<void>; onCancel: () => void }) {
  const t = useT();
  const id = useId();
  const [body, setBody] = useState("");
  const [core, setCore] = useState(false);
  const [saving, setSaving] = useState(false);
  const save = async () => {
    if (!body.trim()) return;
    setSaving(true);
    try {
      await onSave(body.trim(), core ? "core" : "recall");
    } catch {
      // The tab shows the error.
    } finally {
      setSaving(false);
    }
  };
  return (
    <div className="flex flex-col gap-2 rounded-md border border-border p-3">
      <MemoryEditor
        body={body}
        onBody={setBody}
        onSave={() => void save()}
        onCancel={onCancel}
        saving={saving}
        extra={
          <label htmlFor={id} className="flex items-center gap-2 text-sm">
            <input id={id} type="checkbox" checked={core} onChange={(e) => setCore(e.target.checked)} className="size-4 accent-primary" />
            {t("memory.new.core")}
          </label>
        }
      />
    </div>
  );
}
