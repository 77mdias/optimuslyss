import type { ReactNode } from "react";
import { ExternalLink as ExternalIcon } from "lucide-react";
import { useCore } from "../core/core";
import { useT } from "../i18n";

/**
 * Schemes a link may open with (threat model req. 16). Anything else is shown as text.
 * `mailto:` is left out: `app.open_external` accepts only http(s).
 */
export function safeUrl(url: string | undefined, schemes = ["https:", "http:"]) {
  if (!url || !URL.canParse(url)) return undefined;
  const u = new URL(url);
  if (!schemes.includes(u.protocol) || u.username || u.password) return undefined;
  return u.href;
}

/**
 * Opens in the system browser through `app.open_external` (native confirmation in the core);
 * the webview itself never navigates. `title` shows the full URL (design §5.6.7).
 */
export function ExternalLink({ href, children, className }: { href: string; children: ReactNode; className?: string }) {
  const { api } = useCore();
  const t = useT();
  const url = safeUrl(href);
  if (!url) return <>{children}</>;
  return (
    <a
      href={url}
      title={url}
      rel="noreferrer noopener"
      className={className ?? "inline-flex items-center gap-1 text-primary underline underline-offset-2"}
      onClick={(e) => {
        e.preventDefault();
        void api.appOpenExternal({ url }).catch(() => {});
      }}
    >
      {children}
      <ExternalIcon aria-hidden className="inline size-3" />
      <span className="sr-only">{t("common.opensInBrowser")}</span>
    </a>
  );
}
