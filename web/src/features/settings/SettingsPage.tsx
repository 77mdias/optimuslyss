import { useState } from "react";
import { useCore } from "../../core/core";
import { useT } from "../../i18n";
import { fmtDate } from "../../lib/format";
import { setPrefs, usePrefs, type Lang, type Theme } from "../../lib/prefs";
import { ContentHeader } from "../../app/layout";
import { useShell, useTitle } from "../../app/shell-context";
import { Button } from "../../components/ui/button";
import { inputClass } from "../../components/ui/field";

const THEMES: Theme[] = ["system", "light", "dark"];

/**
 * Design §5.8, cut to what M1 has (plan D4, D5, D15): theme and language in localStorage,
 * USD only, catalog shown read-only (no download in M1).
 */
export function SettingsPage() {
  const t = useT();
  const prefs = usePrefs();
  const core = useCore();
  const shell = useShell();
  const [saved, setSaved] = useState(0);
  useTitle(t("settings.title"));

  const save = (patch: Parameters<typeof setPrefs>[0]) => {
    setPrefs(patch);
    setSaved((n) => n + 1);
  };

  return (
    <div className="flex min-w-0 flex-1 flex-col">
      <ContentHeader>
        <h1 className="font-semibold">{t("settings.title")}</h1>
      </ContentHeader>
      <main id="main" tabIndex={-1} data-region className="flex-1 overflow-y-auto p-6">
        <form className="mx-auto flex max-w-xl flex-col gap-8" onSubmit={(e) => e.preventDefault()}>
          <section className="flex flex-col gap-2">
            <h2 className="text-lg font-semibold">{t("settings.appearance")}</h2>
            <fieldset className="flex flex-col gap-1">
              <legend className="mb-1 text-sm font-medium">{t("settings.theme")}</legend>
              {THEMES.map((th) => (
                <label key={th} className="flex items-center gap-2">
                  <input type="radio" name="theme" value={th} checked={prefs.theme === th} onChange={() => save({ theme: th })} className="size-4 accent-primary" />
                  {t(`settings.theme.${th}`)}
                </label>
              ))}
            </fieldset>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="text-lg font-semibold">
              <label htmlFor="lang">{t("settings.language")}</label>
            </h2>
            <select id="lang" className={`${inputClass} w-64`} value={prefs.lang} onChange={(e) => save({ lang: e.target.value as Lang })}>
              <option value="pt-BR" lang="pt-BR">
                Português (Brasil)
              </option>
              <option value="en" lang="en">
                English
              </option>
            </select>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="text-lg font-semibold">{t("settings.currency")}</h2>
            <p className="text-muted">{t("settings.currency.usdOnly")}</p>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="text-lg font-semibold">{t("settings.catalog")}</h2>
            {core.catalog && (
              <p>
                {t("settings.catalog.status", { version: core.catalog.version, date: fmtDate(core.catalog.prices_as_of, prefs.lang) })}{" "}
                {core.catalog.source === "embedded" && <span className="text-muted">{t("settings.catalog.embedded")}</span>}
              </p>
            )}
          </section>

          <section className="flex flex-col items-start gap-2">
            <h2 className="text-lg font-semibold">{t("settings.shortcuts")}</h2>
            <Button onClick={shell.openShortcuts}>{t("shortcuts.title")}</Button>
          </section>

          <div role="status" className="sr-only" key={saved}>
            {saved ? t("settings.saved") : ""}
          </div>
        </form>
      </main>
    </div>
  );
}
