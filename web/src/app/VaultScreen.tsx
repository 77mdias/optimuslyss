import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { KeyRound, LockKeyhole, TriangleAlert } from "lucide-react";
import type { ApiError, VaultStatus } from "../api/bindings";
import { asApiError, useCore } from "../core/core";
import { errorText, useT } from "../i18n";
import { Button } from "../components/ui/button";
import { Field, Input } from "../components/ui/field";
import { useTitle } from "./shell-context";

/** Rough strength, for the meter only; the core decides what is too weak (`weak_password`). */
export function strength(pw: string): "weak" | "ok" | "good" {
  const classes = [/[a-z]/, /[A-Z]/, /\d/, /[^\w\s]/, /\s/].filter((r) => r.test(pw)).length;
  const len = [...pw].length;
  if (len < 12) return "weak";
  return len >= 16 && classes >= 2 ? "good" : "ok";
}

function Frame({ icon, title, children }: { icon: ReactNode; title: string; children: ReactNode }) {
  useTitle(title);
  return (
    <main id="main" className="flex min-h-full items-center justify-center p-6">
      <section className="flex w-full max-w-md flex-col gap-4 rounded-lg border border-border bg-surface p-6">
        <span aria-hidden className="text-primary [&_svg]:size-6">
          {icon}
        </span>
        <h1 className="text-xl font-semibold">{title}</h1>
        {children}
      </section>
    </main>
  );
}

/** Plan §1 (c) "Tela que falta no design: cofre". Shown instead of the shell until the vault opens. */
export function VaultScreen({ vault }: { vault: VaultStatus }) {
  if (vault.state === "needs_password") return <CreatePassword />;
  if (vault.state === "locked") return <Unlock />;
  return <KeyringUnavailable />;
}

function CreatePassword() {
  const t = useT();
  const { api, setVault } = useCore();
  const [pw, setPw] = useState("");
  const [confirm, setConfirm] = useState("");
  const [error, setError] = useState<{ field: "pw" | "confirm"; text: string }>();
  const [busy, setBusy] = useState(false);
  const s = strength(pw);

  async function submit(e: FormEvent) {
    e.preventDefault();
    if ([...pw].length < 12) return setError({ field: "pw", text: t("vault.error.short") });
    if (pw !== confirm) return setError({ field: "confirm", text: t("vault.error.mismatch") });
    const password = pw;
    setPw("");
    setConfirm("");
    setBusy(true);
    try {
      setVault(await api.vaultSetPassword({ password }));
    } catch (err) {
      setError({ field: "pw", text: errorText(t, asApiError(err)) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <Frame icon={<KeyRound />} title={t("vault.needsPassword.title")}>
      <p className="text-muted">{t("vault.needsPassword.body")}</p>
      <form className="flex flex-col gap-4" onSubmit={submit} noValidate>
        <Field label={t("vault.password")} hint={t("vault.passwordHint")} error={error?.field === "pw" ? error.text : undefined} errorRole="alert">
          {(p) => (
            <Input
              {...p}
              type="password"
              autoComplete="new-password"
              autoFocus
              value={pw}
              onChange={(e) => {
                setPw(e.target.value);
                setError(undefined);
              }}
            />
          )}
        </Field>
        {pw && (
          <div className="flex items-center gap-2 text-xs text-muted">
            <meter aria-hidden min={0} max={3} low={1.5} high={2.5} optimum={3} value={{ weak: 1, ok: 2, good: 3 }[s]} className="h-1.5 w-24" />
            <span>{t(`vault.strength.${s}`)}</span>
          </div>
        )}
        <Field label={t("vault.passwordConfirm")} error={error?.field === "confirm" ? error.text : undefined} errorRole="alert">
          {(p) => (
            <Input
              {...p}
              type="password"
              autoComplete="new-password"
              value={confirm}
              onChange={(e) => {
                setConfirm(e.target.value);
                setError(undefined);
              }}
            />
          )}
        </Field>
        <Button type="submit" variant="primary" loading={busy} className="self-end">
          {t("vault.create")}
        </Button>
      </form>
    </Frame>
  );
}

function Unlock() {
  const t = useT();
  const { api, setVault } = useCore();
  const [pw, setPw] = useState("");
  const [error, setError] = useState<ApiError>();
  const [until, setUntil] = useState(0);
  const [now, setNow] = useState(() => Date.now());
  const [busy, setBusy] = useState(false);
  const [forgot, setForgot] = useState(false);
  const wait = Math.max(0, Math.ceil((until - now) / 1000));

  useEffect(() => {
    if (until <= Date.now()) return;
    const id = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(id);
  }, [until]);

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!pw || wait > 0) return;
    const password = pw;
    setPw("");
    setBusy(true);
    try {
      setVault(await api.vaultUnlock({ password }));
    } catch (err) {
      const apiErr = asApiError(err);
      setError(apiErr);
      const seconds = Number(apiErr.params.retry_after_seconds ?? 0);
      setNow(Date.now());
      setUntil(Date.now() + seconds * 1000);
    } finally {
      setBusy(false);
    }
  }

  const text = error && (error.code === "wrong_password" ? (wait > 0 ? t("errors.wrong_password", { seconds: wait }) : t("vault.wrong")) : errorText(t, error));
  return (
    <Frame icon={<LockKeyhole />} title={t("vault.locked.title")}>
      <p className="text-muted">{t("vault.locked.body")}</p>
      <form className="flex flex-col gap-4" onSubmit={submit}>
        <Field label={t("vault.password")} error={text} errorRole="alert">
          {(p) => (
            <Input
              {...p}
              type="password"
              autoComplete="current-password"
              autoFocus
              value={pw}
              onChange={(e) => setPw(e.target.value)}
            />
          )}
        </Field>
        <div className="flex items-center justify-between gap-2">
          <Button variant="link" aria-expanded={forgot} onClick={() => setForgot((f) => !f)}>
            {t("vault.forgot")}
          </Button>
          <Button type="submit" variant="primary" loading={busy} disabled={wait > 0 || !pw}>
            {t("vault.unlock")}
          </Button>
        </div>
        {forgot && <p className="text-sm text-muted">{t("vault.forgot.body")}</p>}
      </form>
    </Frame>
  );
}

function KeyringUnavailable() {
  const t = useT();
  const { api, setVault } = useCore();
  const [busy, setBusy] = useState(false);
  return (
    <Frame icon={<TriangleAlert />} title={t("vault.keyring.title")}>
      <p className="text-muted">{t("vault.keyring.body")}</p>
      <Button
        variant="primary"
        className="self-end"
        loading={busy}
        autoFocus
        onClick={async () => {
          setBusy(true);
          try {
            setVault(await api.vaultStatus({}));
          } finally {
            setBusy(false);
          }
        }}
      >
        {t("common.retry")}
      </Button>
    </Frame>
  );
}
