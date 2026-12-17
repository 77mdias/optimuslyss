import { useRef, useState, type ClipboardEvent, type FormEvent } from "react";
import type { ApiError, Vendor } from "../../api/bindings";
import { asApiError, useCore } from "../../core/core";
import { errorText, useT } from "../../i18n";
import { navigate } from "../../lib/router";
import { showNotice } from "../../lib/notice";
import { hostOf, vendorName } from "../../lib/vendor";
import { Button } from "../../components/ui/button";
import { Dialog } from "../../components/ui/dialog";
import { Field, Input } from "../../components/ui/field";
import { Banner } from "../../components/ui/misc";

const VENDORS = ["anthropic", "openai", "gemini", "openrouter", "openai_compat"] as const;
const KEY_ERRORS = ["invalid_api_key", "permission_denied", "insufficient_quota"];
const URL_ERRORS = ["invalid_base_url", "not_openai_compatible", "tls_error"];
const LOOPBACK = ["localhost", "127.0.0.1", "[::1]"];

export function validUrl(url: string) {
  return /^https?:\/\/[^/\s]+/i.test(url) && URL.canParse(url);
}

/** `http://` to anything but loopback: warn, do not block (design §5.3). */
export function insecureUrl(url: string) {
  if (!validUrl(url)) return false;
  const u = new URL(url);
  return u.protocol === "http:" && !LOOPBACK.includes(u.hostname);
}

type Errors = { key?: string; url?: string; general?: string };

/**
 * Design §5.3. The key lives only in this component's state: never in the URL, storage,
 * a shared store or a message, and it is dropped when the dialog closes.
 */
export function AddProviderDialog({
  open,
  onOpenChange,
  providerId,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  providerId?: string;
}) {
  const t = useT();
  const core = useCore();
  const existing = providerId ? core.providers?.find((p) => p.id === providerId) : undefined;
  const [busy, setBusy] = useState(false);
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      busy={busy}
      title={existing ? t("providers.add.repasteTitle", { label: existing.label }) : t("providers.add.title")}
      onOpenAutoFocus={(e) => {
        const target = (e.target as HTMLElement).querySelector<HTMLElement>(existing ? "#add-key" : "input[name=vendor]:checked");
        if (target) {
          e.preventDefault();
          target.focus();
        }
      }}
    >
      {/* Remounted on every open, so nothing typed survives a close. */}
      {open && (
        <AddProviderForm
          key={providerId ?? "new"}
          existing={existing}
          busy={busy}
          setBusy={setBusy}
          onDone={() => {
            setBusy(false);
            onOpenChange(false);
          }}
        />
      )}
    </Dialog>
  );
}

function AddProviderForm({
  existing,
  busy,
  setBusy,
  onDone,
}: {
  existing?: { id: string; vendor: Vendor; label: string; base_url: string | null };
  busy: boolean;
  setBusy: (b: boolean) => void;
  onDone: () => void;
}) {
  const t = useT();
  const core = useCore();
  const [vendor, setVendor] = useState<Vendor>(existing?.vendor ?? "anthropic");
  const [label, setLabel] = useState(existing?.label ?? vendorName("anthropic", t));
  const [labelEdited, setLabelEdited] = useState(false);
  const [baseUrl, setBaseUrl] = useState(existing?.base_url ?? "");
  const [key, setKey] = useState("");
  const [show, setShow] = useState(false);
  const [errors, setErrors] = useState<Errors>({});
  const keyRef = useRef<HTMLInputElement>(null);
  const urlRef = useRef<HTMLInputElement>(null);
  const submitRef = useRef<HTMLButtonElement>(null);
  const toggleRef = useRef<HTMLButtonElement>(null);
  const compat = vendor === "openai_compat";
  const name = vendorName(vendor, t);

  function pickVendor(v: Vendor) {
    setVendor(v);
    if (!labelEdited) setLabel(vendorName(v, t));
    setErrors({});
  }

  function onPaste(e: ClipboardEvent<HTMLInputElement>) {
    e.preventDefault();
    const el = e.currentTarget;
    const pasted = e.clipboardData.getData("text").trim();
    setKey((k) => k.slice(0, el.selectionStart ?? k.length) + pasted + k.slice(el.selectionEnd ?? k.length));
  }

  function checkUrl() {
    if (compat && !validUrl(baseUrl.trim())) {
      setErrors((x) => ({ ...x, url: t("providers.add.error.urlInvalid") }));
      return false;
    }
    setErrors((x) => ({ ...x, url: undefined }));
    return true;
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    setShow(false);
    const k = key.trim();
    setKey(k);
    if (!existing && !checkUrl()) return urlRef.current?.focus();
    if (!k || /\s/.test(k)) {
      setErrors({ key: t(k ? "providers.add.error.keySpaces" : "providers.add.error.keyEmpty") });
      return keyRef.current?.focus();
    }
    setErrors({});
    setBusy(true);
    try {
      const provider = await core.addProvider({
        provider_id: existing?.id ?? null,
        vendor,
        label: label.trim() || name,
        base_url: compat ? baseUrl.trim() : null,
        key: k,
      });
      const list = core.models[provider.id];
      const count = list && "models" in list ? list.models.length : (await core.api.modelList({ provider_id: provider.id })).models.length;
      showNotice({ tone: "success", text: t("providers.add.success", { count }), providerId: provider.id });
      onDone();
      navigate({ page: "providers", id: provider.id });
    } catch (err) {
      setBusy(false);
      showError(asApiError(err));
    }
  }

  function showError(err: ApiError) {
    const text = `${errorText(t, err, { vendor: name, host: hostOf(compat ? baseUrl : null) || name })} ${t("providers.add.nothingSaved")}`;
    if (KEY_ERRORS.includes(err.code)) {
      setErrors({ key: text });
      setTimeout(() => keyRef.current?.focus(), 0);
    } else if (URL_ERRORS.includes(err.code) && compat && !existing) {
      setErrors({ url: text });
      setTimeout(() => urlRef.current?.focus(), 0);
    } else {
      setErrors({ general: text });
      setTimeout(() => submitRef.current?.focus(), 0);
    }
  }

  return (
    <form className="flex flex-col gap-4" onSubmit={submit} noValidate aria-busy={busy || undefined}>
      {existing ? (
        <p className="text-muted">{vendorName(existing.vendor, t)}</p>
      ) : (
        <fieldset className="flex flex-col gap-1" disabled={busy}>
          <legend className="mb-1 text-sm font-medium">{t("providers.add.vendor")}</legend>
          {VENDORS.map((v) => (
            <label key={v} className="flex items-center gap-2">
              <input type="radio" name="vendor" value={v} checked={vendor === v} onChange={() => pickVendor(v)} className="size-4 accent-primary" />
              {t(`providers.add.vendor.${v}`)}
            </label>
          ))}
        </fieldset>
      )}
      {!existing && (
        <Field label={t("providers.add.label")} hint={t("providers.add.label.hint")}>
          {(p) => (
            <Input
              {...p}
              value={label}
              readOnly={busy}
              maxLength={100}
              onChange={(e) => {
                setLabel(e.target.value);
                setLabelEdited(true);
              }}
            />
          )}
        </Field>
      )}
      {(compat || existing?.base_url) && (
        <Field label={t("providers.add.baseUrl")} hint={t("providers.add.baseUrl.hint")} error={errors.url}>
          {(p) => (
            <Input
              {...p}
              ref={urlRef}
              type="url"
              inputMode="url"
              placeholder="https://"
              value={baseUrl}
              readOnly={busy || !!existing}
              spellCheck={false}
              autoCapitalize="off"
              onChange={(e) => {
                setBaseUrl(e.target.value);
                setErrors((x) => ({ ...x, url: undefined }));
              }}
              onBlur={() => baseUrl && checkUrl()}
            />
          )}
        </Field>
      )}
      {compat && insecureUrl(baseUrl.trim()) && !errors.url && (
        <Banner tone="warning" live={false}>
          {t("providers.add.baseUrl.insecure")}
        </Banner>
      )}
      <Field id="add-key" label={t("providers.add.key")} error={errors.key} hint={t("providers.add.key.safety")}>
        {(p) => (
          <div className="flex gap-2">
            <Input
              {...p}
              ref={keyRef}
              type={show ? "text" : "password"}
              autoComplete="off"
              spellCheck={false}
              autoCapitalize="off"
              autoCorrect="off"
              readOnly={busy}
              value={key}
              onPaste={onPaste}
              onChange={(e) => setKey(e.target.value)}
              onBlur={(e) => e.relatedTarget !== toggleRef.current && setShow(false)}
              className="font-mono"
            />
            <Button ref={toggleRef} aria-pressed={show} disabled={busy} onClick={() => setShow((s) => !s)}>
              {t(show ? "providers.add.key.hide" : "providers.add.key.show")}
            </Button>
          </div>
        )}
      </Field>
      {errors.general && <Banner tone="danger">{errors.general}</Banner>}
      <div className="flex justify-end gap-2">
        <Button disabled={busy} onClick={onDone}>
          {t("providers.add.cancel")}
        </Button>
        <Button ref={submitRef} type="submit" variant="primary" loading={busy}>
          {t(busy ? "providers.add.testing" : "providers.add.submit")}
        </Button>
      </div>
    </form>
  );
}
