import { useId, useState } from "react";
import { Plus, TerminalSquare, X } from "lucide-react";
import type { McpServer, McpStartMode, McpTransport } from "../../api/bindings";
import { asApiError, useCore } from "../../core/core";
import { errorText, useT } from "../../i18n";
import { cn } from "../../lib/utils";
import { Button } from "../../components/ui/button";
import { Dialog } from "../../components/ui/dialog";
import { inputClass, textareaClass } from "../../components/ui/field";
import { Banner, IconButton } from "../../components/ui/misc";

/** A name + secret row. `value: null` keeps the stored secret (edit), shown as `••••` + 4. */
type Row = { key: number; name: string; value: string | null; hint?: string };

const NAME = /^[a-zA-Z0-9_-]{1,40}$/;

/** `https://`, or `http://` only on this computer (design 5.11.1). */
export function urlProblem(url: string): "invalid" | "insecure" | undefined {
  if (!URL.canParse(url)) return "invalid";
  const u = new URL(url);
  if (u.protocol === "https:") return undefined;
  if (u.protocol === "http:" && ["localhost", "127.0.0.1", "[::1]"].includes(u.hostname)) return undefined;
  return u.protocol === "http:" ? "insecure" : "invalid";
}

/**
 * Design 5.11.1. Every variable and header value is a secret: typed here once, sent in the ★
 * command, never shown again (`••••` + 4 after saving). Local: saves, then the native dialog shows
 * the whole command line and it starts. Remote: tests first and saves only if it answers.
 */
export function McpServerDialog({ server, onClose, onSaved }: { server?: McpServer; onClose: () => void; onSaved: (s: McpServer) => void }) {
  const t = useT();
  const core = useCore();
  const id = useId();
  let n = 0;
  const rows = (list: { name: string; fingerprint: string }[]): Row[] => list.map((x) => ({ key: n++, name: x.name, value: null, hint: x.fingerprint }));
  const [transport, setTransport] = useState<McpTransport>(server?.transport ?? "stdio");
  const [name, setName] = useState(server?.name ?? "");
  const [command, setCommand] = useState(server?.command ?? "");
  const [args, setArgs] = useState(server?.args.join("\n") ?? "");
  const [url, setUrl] = useState(server?.url ?? "");
  const [env, setEnv] = useState<Row[]>(() => rows(server?.env ?? []));
  const [headers, setHeaders] = useState<Row[]>(() => rows(server?.headers ?? []));
  const [start, setStart] = useState<McpStartMode>(server?.start ?? "on_demand");
  const [network, setNetwork] = useState(server?.uses_network ?? false);
  const [errors, setErrors] = useState<{ name?: string; command?: string; url?: string }>({});
  const [error, setError] = useState<ReturnType<typeof asApiError>>();
  const [busy, setBusy] = useState(false);
  const argList = args.split("\n").map((x) => x.trim()).filter(Boolean);
  // The secrets are bound to the command or URL (A-14): changing it asks for every value again.
  const rebound = !!server && (command !== (server.command ?? "") || argList.join("\n") !== server.args.join("\n") || url !== (server.url ?? ""));

  async function submit() {
    const e: typeof errors = {};
    if (!NAME.test(name)) e.name = t("mcp.add.name.invalid");
    if (transport === "stdio" && !command.trim()) e.command = t("mcp.add.command.required");
    if (transport === "http") {
      const p = urlProblem(url.trim());
      if (p) e.url = t(p === "insecure" ? "mcp.add.url.insecure" : "mcp.add.url.invalid");
    }
    setErrors(e);
    if (Object.keys(e).length) return;
    const list = transport === "stdio" ? env : headers;
    if (new Set(list.map((r) => r.name.trim())).size !== list.length) return;
    setBusy(true);
    setError(undefined);
    try {
      const secrets = (r: Row[]) => r.filter((x) => x.name.trim());
      const saved = server
        ? await core.api.mcpUpdate({
            server_id: server.id,
            name,
            command: transport === "stdio" ? command.trim() : null,
            args: transport === "stdio" ? argList : [],
            url: transport === "http" ? url.trim() : null,
            env: secrets(env).map((r) => ({ name: r.name.trim(), value: r.value })),
            headers: secrets(headers).map((r) => ({ name: r.name.trim(), value: r.value })),
            start,
            uses_network: transport === "http" || network,
          })
        : await core.api.mcpAdd({
            name,
            transport,
            command: transport === "stdio" ? command.trim() : null,
            args: transport === "stdio" ? argList : [],
            url: transport === "http" ? url.trim() : null,
            env: transport === "stdio" ? secrets(env).map((r) => ({ name: r.name.trim(), value: r.value ?? "" })) : [],
            headers: transport === "http" ? secrets(headers).map((r) => ({ name: r.name.trim(), value: r.value ?? "" })) : [],
            start,
            uses_network: transport === "http" || network,
          });
      onSaved(saved);
    } catch (err) {
      const ae = asApiError(err);
      if (ae.code === "mcp_name_taken") setErrors({ name: errorText(t, ae) });
      else if (ae.code === "mcp_insecure_url") setErrors({ url: t("mcp.add.url.insecure") });
      else if (ae.code !== "confirmation_cancelled") setError(ae);
    } finally {
      setBusy(false);
    }
  }

  const field = (key: "name" | "command" | "url", label: string, value: string, set: (v: string) => void, hint?: string, mono?: boolean) => (
    <div className="flex flex-col gap-1">
      <label htmlFor={`${id}-${key}`} className="text-sm font-medium">
        {label}
      </label>
      <input
        id={`${id}-${key}`}
        value={value}
        onChange={(e) => set(e.target.value)}
        aria-invalid={errors[key] ? true : undefined}
        aria-describedby={cn(errors[key] && `${id}-${key}-error`, hint && `${id}-${key}-hint`) || undefined}
        className={cn(inputClass, mono && "font-mono")}
        spellCheck={false}
        autoComplete="off"
      />
      {errors[key] && (
        <p id={`${id}-${key}-error`} className="text-sm text-destructive">
          {errors[key]}
        </p>
      )}
      {hint && (
        <p id={`${id}-${key}-hint`} className="text-xs text-muted">
          {hint}
        </p>
      )}
    </div>
  );

  return (
    <Dialog open onOpenChange={(o) => !o && onClose()} title={server ? t("mcp.edit.title", { name: server.name }) : t("mcp.add.title")} busy={busy} className="max-w-[600px]">
      <form
        className="flex flex-col gap-4"
        noValidate
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        {error && (
          <Banner tone="danger">
            {errorText(t, error)}
            {!server && transport === "http" && <span className="block">{t("mcp.add.nothingSaved")}</span>}
          </Banner>
        )}
        {server && server.state === "running" && <Banner tone="info" live={false}>{t("mcp.edit.restart")}</Banner>}
        {!server && (
          <fieldset className="flex flex-col gap-1">
            <legend className="mb-1 text-sm font-medium">{t("mcp.add.type")}</legend>
            <div className="grid gap-2 min-[480px]:grid-cols-2">
              {(["stdio", "http"] as const).map((k) => (
                <label key={k} className="flex cursor-pointer items-center gap-2 rounded-md border border-border-strong px-3 py-2 has-[:checked]:border-primary has-[:checked]:bg-accent-soft">
                  <input type="radio" name={`${id}-type`} checked={transport === k} onChange={() => setTransport(k)} className="size-4 accent-primary" />
                  {t(k === "stdio" ? "mcp.add.stdio" : "mcp.add.http")}
                </label>
              ))}
            </div>
          </fieldset>
        )}
        {field("name", t("mcp.add.name"), name, setName, t("mcp.add.name.hint"), true)}
        {transport === "stdio" ? (
          <>
            {field("command", t("mcp.add.command"), command, setCommand, undefined, true)}
            <div className="flex flex-col gap-1">
              <label htmlFor={`${id}-args`} className="text-sm font-medium">
                {t("mcp.add.args")}
              </label>
              <textarea id={`${id}-args`} rows={3} value={args} onChange={(e) => setArgs(e.target.value)} spellCheck={false} className={cn(textareaClass, "font-mono")} />
            </div>
            <Secrets title={t("mcp.add.env")} add={t("mcp.add.env.add")} nameLabel={t("mcp.add.env.name")} rows={env} onRows={setEnv} rebound={rebound} />
            <fieldset className="flex flex-col gap-1">
              <legend className="mb-1 text-sm font-medium">{t("mcp.add.start")}</legend>
              {(["on_demand", "always"] as const).map((k) => (
                <label key={k} className="flex items-center gap-2">
                  <input type="radio" name={`${id}-start`} checked={start === k} onChange={() => setStart(k)} className="size-4 accent-primary" />
                  {t(k === "on_demand" ? "mcp.add.start.onDemand" : "mcp.add.start.always")}
                </label>
              ))}
            </fieldset>
            <label className="flex items-start gap-2">
              <input type="checkbox" checked={network} onChange={(e) => setNetwork(e.target.checked)} className="mt-0.5 size-4 accent-primary" aria-describedby={`${id}-net-hint`} />
              <span>
                {t("mcp.add.network")}
                <span id={`${id}-net-hint`} className="block text-xs text-muted">
                  {t("mcp.add.network.hint")}
                </span>
              </span>
            </label>
            <p className="flex items-start gap-2 text-sm text-muted">
              <TerminalSquare aria-hidden className="mt-0.5 size-4 shrink-0" />
              {t("mcp.add.stdio.warning")}
            </p>
          </>
        ) : (
          <>
            {field("url", t("mcp.add.url"), url, setUrl, undefined, true)}
            <Secrets title={t("mcp.add.headers")} add={t("mcp.add.headers.add")} nameLabel={t("mcp.add.headers.name")} rows={headers} onRows={setHeaders} rebound={rebound} />
          </>
        )}
        <div className="flex justify-end gap-2">
          <Button onClick={onClose} disabled={busy}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" variant="primary" loading={busy}>
            {server ? t("common.save") : t(transport === "stdio" ? "mcp.add.saveStart" : "mcp.add.testSave")}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

/** Design 12 `KeyValueList` + `SecretField`: name and value rows; values are passwords with "Mostrar". */
function Secrets({ title, add, nameLabel, rows, onRows, rebound }: { title: string; add: string; nameLabel: string; rows: Row[]; onRows: (r: Row[]) => void; rebound: boolean }) {
  const t = useT();
  const id = useId();
  const set = (key: number, patch: Partial<Row>) => onRows(rows.map((r) => (r.key === key ? { ...r, ...patch } : r)));
  const dup = (r: Row) => !!r.name.trim() && rows.filter((x) => x.name.trim() === r.name.trim()).length > 1;
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="mb-1 text-sm font-medium">{title}</legend>
      {rebound && rows.some((r) => r.value === null) && <p className="text-sm text-warning">{t("mcp.add.secret.rebind")}</p>}
      {rows.map((r) => (
        <div key={r.key} className="flex flex-wrap items-start gap-2">
          <div className="flex flex-col gap-1">
            <input
              aria-label={nameLabel}
              value={r.name}
              readOnly={r.value === null}
              aria-invalid={dup(r) || undefined}
              aria-describedby={dup(r) ? `${id}-${r.key}-dup` : undefined}
              onChange={(e) => set(r.key, { name: e.target.value })}
              className={cn(inputClass, "w-44 font-mono")}
              spellCheck={false}
              autoComplete="off"
            />
            {dup(r) && (
              <p id={`${id}-${r.key}-dup`} className="text-xs text-destructive">
                {t("mcp.add.kv.dup")}
              </p>
            )}
          </div>
          {r.value === null ? (
            <span className="flex h-control items-center gap-2">
              <span className="font-mono text-sm text-muted">{t("mcp.config.secret", { hint: r.hint ?? "" })}</span>
              <Button size="sm" variant="ghost" onClick={() => set(r.key, { value: "" })}>
                {t("mcp.add.secret.replace")}
              </Button>
            </span>
          ) : (
            <SecretField label={t("mcp.add.kv.value", { name: r.name || "…" })} value={r.value} onChange={(v) => set(r.key, { value: v })} />
          )}
          <IconButton label={t("mcp.add.kv.remove", { name: r.name || "…" })} onClick={() => onRows(rows.filter((x) => x.key !== r.key))}>
            <X aria-hidden />
          </IconButton>
        </div>
      ))}
      <Button size="sm" variant="ghost" className="self-start" onClick={() => onRows([...rows, { key: Math.max(-1, ...rows.map((r) => r.key)) + 1, name: "", value: "" }])}>
        <Plus aria-hidden />
        {add}
      </Button>
    </fieldset>
  );
}

function SecretField({ label, value, onChange }: { label: string; value: string; onChange: (v: string) => void }) {
  const t = useT();
  const [show, setShow] = useState(false);
  return (
    <span className="flex items-center gap-1">
      <input aria-label={label} type={show ? "text" : "password"} value={value} onChange={(e) => onChange(e.target.value)} autoComplete="new-password" spellCheck={false} className={cn(inputClass, "w-52 font-mono")} />
      <Button size="sm" variant="ghost" aria-pressed={show} onClick={() => setShow((s) => !s)}>
        {t("mcp.add.secret.show")}
      </Button>
    </span>
  );
}
