import { KeyRound, Laptop } from "lucide-react";
import type { Provider } from "../../api/bindings";
import { useCore } from "../../core/core";
import { useT } from "../../i18n";
import { hasNoModels, hostOf, vendorName } from "../../lib/vendor";
import { useShell, useTitle } from "../../app/shell-context";
import { ExternalLink } from "../../components/external-link";
import { Button } from "../../components/ui/button";

/**
 * Design §5.1-A: nothing configured and nothing local usable. Not a wizard: the empty state
 * of Conversas with two paths side by side.
 */
export function Onboarding() {
  const t = useT();
  const core = useCore();
  const shell = useShell();
  useTitle(t("onboarding.title"));
  const locals = core.providers?.filter((p) => p.kind === "local") ?? [];
  // Found but not confirmed as the owner's (D6): shown as found, with the confirmation.
  const detected = locals.find((p) => p.status === "detected");
  // Answers but has no models (§5.1-A, last paragraph).
  const empty = locals.find((p) => hasNoModels(p, core.models[p.id]));
  const testing = detected && core.testing.includes(detected.id);

  return (
    <main id="main" tabIndex={-1} data-region className="flex-1 overflow-y-auto p-8">
      <div className="mx-auto flex max-w-3xl flex-col gap-6">
        <div>
          <h1 className="text-xl font-semibold">{t("onboarding.title")}</h1>
          <p className="mt-1 text-muted">{t("onboarding.subtitle")}</p>
        </div>
        <div className="grid gap-4 md:grid-cols-2">
          <section className="flex flex-col items-start gap-3 rounded-lg border border-border bg-surface p-5">
            <KeyRound aria-hidden className="size-5 text-primary" />
            <h2 className="font-semibold">{t("onboarding.apiKey.title")}</h2>
            <p className="text-muted">{t("onboarding.apiKey.body")}</p>
            <Button variant="primary" autoFocus onClick={() => shell.openAddProvider()}>
              {t("onboarding.apiKey.cta")}
            </Button>
          </section>
          <section className="flex flex-col items-start gap-3 rounded-lg border border-border bg-surface p-5">
            <Laptop aria-hidden className="size-5 text-primary" />
            <h2 className="font-semibold">{t("onboarding.local.title")}</h2>
            <p role="status" className="text-muted">
              {core.scanning
                ? t("onboarding.local.searching")
                : detected
                  ? t("onboarding.local.detected", { vendor: vendorName(detected.vendor, t), host: hostOf(detected.base_url) })
                  : empty
                    ? noModelsText(t, empty)
                    : t("onboarding.local.none")}
            </p>
            {detected && !core.scanning && (
              <Button loading={testing} onClick={() => void core.testProvider(detected.id)}>
                {t("providers.detail.confirmLocal.cta")}
              </Button>
            )}
            {!core.scanning && !detected && (
              <>
                <div className="flex flex-wrap gap-2">
                  <Button onClick={() => void core.scanLocal()}>{t("onboarding.local.retry")}</Button>
                  <Button variant="ghost" onClick={shell.openLocalAddress}>
                    {t("onboarding.local.manual")}
                  </Button>
                </div>
                <p className="flex flex-wrap gap-x-2 text-sm">
                  <ExternalLink href="https://ollama.com/download">{t("onboarding.local.getOllama")}</ExternalLink>
                  <span aria-hidden>·</span>
                  <ExternalLink href="https://lmstudio.ai/">{t("onboarding.local.getLmStudio")}</ExternalLink>
                </p>
              </>
            )}
          </section>
        </div>
      </div>
    </main>
  );
}

function noModelsText(t: ReturnType<typeof useT>, p: Provider) {
  return p.vendor === "lmstudio" ? t("onboarding.local.noModels.lmstudio") : t("onboarding.local.noModels.ollama", { vendor: vendorName(p.vendor, t) });
}
