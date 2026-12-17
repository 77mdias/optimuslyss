import { useState, type FormEvent } from "react";
import { useCore } from "../../core/core";
import { useT } from "../../i18n";
import { navigate } from "../../lib/router";
import { vendorName } from "../../lib/vendor";
import { Button } from "../../components/ui/button";
import { Dialog } from "../../components/ui/dialog";
import { Field, Input, inputClass } from "../../components/ui/field";

const PORTS = { ollama: 11434, lmstudio: 1234 } as const;
type LocalVendor = keyof typeof PORTS;

/** Design §5.4 "Informar endereço". */
export function LocalAddressDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title={t("providers.local.title")} busy={busy}>
      {open && (
        <LocalForm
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

function LocalForm({ busy, setBusy, onDone }: { busy: boolean; setBusy: (b: boolean) => void; onDone: () => void }) {
  const t = useT();
  const core = useCore();
  const [vendor, setVendor] = useState<LocalVendor>("ollama");
  const [host, setHost] = useState("127.0.0.1");
  const [port, setPort] = useState(String(PORTS.ollama));
  const [error, setError] = useState<string>();
  const [portError, setPortError] = useState<string>();

  async function submit(e: FormEvent) {
    e.preventDefault();
    const n = Number(port);
    if (!Number.isInteger(n) || n < 1 || n > 65535) return setPortError(t("providers.local.portInvalid"));
    setPortError(undefined);
    setError(undefined);
    setBusy(true);
    try {
      const found = await core.scanLocal({ vendor, host: host.trim(), port: n });
      if (found[0]) {
        onDone();
        navigate({ page: "providers", id: found[0].id });
        return;
      }
    } catch {
      // Same message as "nothing answered": the core does not say more about a local probe.
    }
    setBusy(false);
    setError(t("providers.local.notFoundAt", { address: `${host.trim()}:${n}`, vendor: vendorName(vendor, t) }));
  }

  return (
    <form className="flex flex-col gap-4" onSubmit={submit} noValidate>
      <Field label={t("providers.local.server")}>
        {(p) => (
          <select
            {...p}
            className={inputClass}
            value={vendor}
            disabled={busy}
            onChange={(e) => {
              const v = e.target.value as LocalVendor;
              if (port === String(PORTS[vendor])) setPort(String(PORTS[v]));
              setVendor(v);
            }}
          >
            <option value="ollama">Ollama</option>
            <option value="lmstudio">LM Studio</option>
          </select>
        )}
      </Field>
      <div className="flex gap-3">
        <Field label={t("providers.local.host")} className="flex-1">
          {(p) => <Input {...p} value={host} readOnly={busy} spellCheck={false} onChange={(e) => setHost(e.target.value)} />}
        </Field>
        <Field label={t("providers.local.port")} error={portError} className="w-28">
          {(p) => <Input {...p} inputMode="numeric" value={port} readOnly={busy} onChange={(e) => setPort(e.target.value)} />}
        </Field>
      </div>
      {error && (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}
      <div className="flex justify-end gap-2">
        <Button disabled={busy} onClick={onDone}>
          {t("common.cancel")}
        </Button>
        <Button type="submit" variant="primary" loading={busy}>
          {t(busy ? "providers.local.searching" : "providers.local.submit")}
        </Button>
      </div>
    </form>
  );
}
