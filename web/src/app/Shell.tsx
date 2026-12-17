import { lazy, Suspense, useEffect, useState, type ReactNode } from "react";
import { Coins, Hexagon, MessagesSquare, PlugZap, Settings, TriangleAlert } from "lucide-react";
import { useCore } from "../core/core";
import { useT, type MessageKey } from "../i18n";
import { navigate, useRoute, type Route } from "../lib/router";
import { cn } from "../lib/utils";
import { Button } from "../components/ui/button";
import { Dialog } from "../components/ui/dialog";
import { Skeleton } from "../components/ui/misc";
import { ShellCtx, useTitle } from "./shell-context";
import { VaultScreen } from "./VaultScreen";
import { LocalAddressDialog } from "../features/providers/LocalAddressDialog";
import { ChatPage } from "../features/chat/ChatPage";

// Chat is the landing screen; the rest loads on first use (route chunks).
const ProvidersPage = lazy(() => import("../features/providers/ProvidersPage").then((m) => ({ default: m.ProvidersPage })));
const CostsPage = lazy(() => import("../features/costs/CostsPage").then((m) => ({ default: m.CostsPage })));
const SettingsPage = lazy(() => import("../features/settings/SettingsPage").then((m) => ({ default: m.SettingsPage })));
const AddProviderDialog = lazy(() => import("../features/providers/AddProviderDialog").then((m) => ({ default: m.AddProviderDialog })));

/** Moves focus to the next (or previous) landmark marked `data-region` (F6, design §4.4). */
export function cycleRegion(back: boolean) {
  const regions = [...document.querySelectorAll<HTMLElement>("[data-region]")];
  if (!regions.length) return;
  const at = regions.findIndex((r) => r.contains(document.activeElement));
  const next = regions[(at + (back ? -1 : 1) + regions.length) % regions.length];
  if (!next) return;
  const target = next.querySelector<HTMLElement>("[aria-current='page'], textarea, input, button, a[href], [tabindex='0']") ?? next;
  if (target === next) next.tabIndex = -1;
  target.focus();
}

export function Shell() {
  const core = useCore();
  const t = useT();
  const [add, setAdd] = useState<{ open: boolean; providerId?: string; loaded?: boolean }>({ open: false });
  const [local, setLocal] = useState(false);
  const [shortcuts, setShortcuts] = useState(false);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const ctrl = e.ctrlKey || e.metaKey;
      if (ctrl && !e.shiftKey && e.key.toLowerCase() === "n") {
        e.preventDefault();
        navigate({ page: "chat" });
        setTimeout(() => document.getElementById("composer")?.focus(), 0);
      } else if (ctrl && e.key === ",") {
        e.preventDefault();
        navigate({ page: "settings" });
      } else if (ctrl && e.key === "/") {
        e.preventDefault();
        setShortcuts(true);
      } else if (e.key === "F6") {
        e.preventDefault();
        cycleRegion(e.shiftKey);
      }
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, []);

  if (core.boot.phase === "failed") return <BootFailed code={core.boot.code} />;
  if (core.boot.phase === "connecting" || !core.vault) return <BootSkeleton />;
  if (core.vault.state !== "unlocked" && core.vault.state !== "key_lost") return <VaultScreen vault={core.vault} />;

  return (
    <ShellCtx.Provider
      value={{
        openAddProvider: (providerId) => setAdd({ open: true, providerId, loaded: true }),
        openLocalAddress: () => setLocal(true),
        openShortcuts: () => setShortcuts(true),
      }}
    >
      <a
        href="#composer"
        onClick={(e) => {
          e.preventDefault();
          (document.getElementById("composer") ?? document.getElementById("main"))?.focus();
        }}
        className="sr-only z-50 rounded-md bg-surface px-3 py-2 focus:not-sr-only focus:fixed focus:left-2 focus:top-2"
      >
        {t("app.skip")}
      </a>
      <div className="flex h-full">
        <Rail />
        {!core.providers ? <ContentSkeleton /> : <Page />}
      </div>
      {add.loaded && (
        <Suspense>
          <AddProviderDialog open={add.open} providerId={add.providerId} onOpenChange={(open) => setAdd((a) => ({ ...a, open }))} />
        </Suspense>
      )}
      <LocalAddressDialog open={local} onOpenChange={setLocal} />
      <ShortcutsDialog open={shortcuts} onOpenChange={setShortcuts} />
    </ShellCtx.Provider>
  );
}

function Page() {
  const route = useRoute();
  if (route.page === "chat") return <ChatPage id={route.id} />;
  return (
    <Suspense fallback={<ContentSkeleton />}>
      {route.page === "providers" ? <ProvidersPage id={route.id} /> : route.page === "costs" ? <CostsPage /> : <SettingsPage />}
    </Suspense>
  );
}

const railItems: { route: Route; icon: typeof MessagesSquare; label: "nav.chat" | "nav.providers" | "nav.costs" | "nav.settings" }[] = [
  { route: { page: "chat" }, icon: MessagesSquare, label: "nav.chat" },
  { route: { page: "providers" }, icon: PlugZap, label: "nav.providers" },
  { route: { page: "costs" }, icon: Coins, label: "nav.costs" },
  { route: { page: "settings" }, icon: Settings, label: "nav.settings" },
];

function Rail() {
  const t = useT();
  const route = useRoute();
  const item = ({ route: r, icon: Icon, label }: (typeof railItems)[number]) => {
    const active = route.page === r.page;
    return (
      <li key={label}>
        <a
          href={`#/${r.page}`}
          aria-current={active ? "page" : undefined}
          className={cn(
            "flex w-16 flex-col items-center gap-1 rounded-md py-2 text-xs text-muted hover:bg-background",
            active && "bg-accent-soft text-primary hover:bg-accent-soft",
          )}
        >
          <Icon aria-hidden className="size-5" />
          {/* The visible text is the name (no aria-label to disagree with it, WCAG 2.5.3); soft hyphens
              only break words wider than the rail. Under 720 px it stays for screen readers only. */}
          <span className="max-w-full text-center leading-tight max-[719px]:sr-only">
            {t(`${label}.rail`)}
          </span>
        </a>
      </li>
    );
  };
  return (
    <nav aria-label={t("nav.main")} data-region className="flex w-rail shrink-0 flex-col items-center border-r border-border bg-sunken py-2">
      {/* Slot for the instance picker (SRV-02, M7); just the app mark in M1. */}
      <div aria-hidden className="mb-2 flex h-10 items-center text-primary">
        <Hexagon className="size-6" />
      </div>
      <ul className="flex flex-col gap-1">{railItems.slice(0, 1).map(item)}</ul>
      <ul className="mt-auto flex flex-col gap-1">{railItems.slice(1).map(item)}</ul>
    </nav>
  );
}

function BootSkeleton() {
  const t = useT();
  useTitle(t("app.boot.connecting"));
  return (
    <div className="flex h-full">
      <div role="status" className="sr-only">
        {t("app.boot.connecting")}
      </div>
      <div className="w-rail shrink-0 border-r border-border bg-sunken" />
      <ContentSkeleton />
    </div>
  );
}

function ContentSkeleton() {
  return (
    <>
      <div className="flex w-list shrink-0 flex-col gap-3 border-r border-border bg-sunken p-4 max-[1099px]:hidden">
        {Array.from({ length: 6 }, (_, i) => (
          <Skeleton key={i} className="h-5" />
        ))}
      </div>
      <div className="flex flex-1 flex-col gap-4 p-8">
        <Skeleton className="h-6 w-1/3" />
        <Skeleton className="h-24 w-2/3" />
      </div>
    </>
  );
}

function BootFailed({ code }: { code: string }) {
  const t = useT();
  const { start } = useCore();
  useTitle(t("app.boot.failed.title"));
  return (
    <main id="main" className="flex h-full items-center justify-center p-6">
      <section className="flex max-w-md flex-col items-start gap-3">
        <TriangleAlert aria-hidden className="size-6 text-destructive" />
        <h1 className="text-xl font-semibold">{t("app.boot.failed.title")}</h1>
        <p className="text-muted">{t("app.boot.failed.body")}</p>
        <Button variant="primary" autoFocus onClick={start}>
          {t("app.boot.failed.retry")}
        </Button>
        <p className="select-text text-xs text-muted">{t("app.boot.failed.code", { code })}</p>
      </section>
    </main>
  );
}

const SHORTCUTS: [string, MessageKey][] = [
  ["Ctrl+N", "shortcuts.newChat"],
  ["Ctrl+,", "shortcuts.settings"],
  ["Ctrl+/", "shortcuts.help"],
  ["F6 / Shift+F6", "shortcuts.regions"],
  ["Enter", "shortcuts.send"],
  ["Shift+Enter", "shortcuts.newline"],
  ["Esc", "shortcuts.stop"],
  ["Ctrl+Shift+M", "shortcuts.model"],
  ["Alt+↑ / Alt+↓", "shortcuts.prevNext"],
  ["F2", "shortcuts.rename"],
  ["Delete", "shortcuts.delete"],
  ["Ctrl + / - / 0", "shortcuts.zoom"],
];

function ShortcutsDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }): ReactNode {
  const t = useT();
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title={t("shortcuts.title")}>
      <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2">
        {SHORTCUTS.map(([keys, label]) => (
          <div key={label} className="contents">
            <dt>
              <kbd className="rounded-sm border border-border bg-sunken px-1 font-mono text-sm">{keys}</kbd>
            </dt>
            <dd>{t(label)}</dd>
          </div>
        ))}
      </dl>
    </Dialog>
  );
}
