import { useLayoutEffect, useRef, type ReactNode } from "react";
import * as D from "@radix-ui/react-dialog";
import * as A from "@radix-ui/react-alert-dialog";
import { X } from "lucide-react";
import { cn } from "../../lib/utils";
import { useT } from "../../i18n";
import { Button } from "./button";

/**
 * Radix gives focus back to its own Trigger, but these dialogs open from code (a menu item,
 * a shortcut, another screen). So the last element focused outside any layer is remembered,
 * and focus goes back to it on close (WCAG 2.4.3), e.g. "Adicionar provedor" closed with Esc.
 */
let lastOutside: HTMLElement | null = null;
const LAYERS = "[role=dialog], [role=alertdialog], [role=menu], [role=listbox]";
if (typeof document !== "undefined") {
  const remember = (el: Element | null) => {
    if (el instanceof HTMLElement && !el.closest(LAYERS)) lastOutside = el;
  };
  document.addEventListener("focusin", (e) => remember(e.target as Element), true);
  // A Radix menu trigger cancels focus on pointerdown, so the click is remembered too.
  document.addEventListener("pointerdown", (e) => remember((e.target as Element).closest?.("button, a, [tabindex]") ?? null), true);
}

function useReturnFocus(open: boolean) {
  const opener = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    if (open) opener.current = lastOutside;
  }, [open]);
  return (e: Event) => {
    const el = opener.current;
    if (el?.isConnected) {
      e.preventDefault();
      el.focus();
    }
  };
}

const overlay = "anim-overlay fixed inset-0 z-40 bg-overlay";
const panel =
  "anim-dialog fixed left-1/2 top-1/2 z-50 flex max-h-[calc(100vh-32px)] w-[calc(100vw-32px)] max-w-lg -translate-x-1/2 -translate-y-1/2 flex-col gap-4 overflow-y-auto rounded-lg bg-surface p-6 shadow-overlay";

/**
 * Design §12 `Dialog`. `busy` sets `aria-busy` and blocks every way out (Esc, outside
 * click, the close button) while the core is working, as in "Adicionar provedor" §5.3.
 */
export function Dialog({
  open,
  onOpenChange,
  title,
  description,
  busy,
  children,
  className,
  onOpenAutoFocus,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: ReactNode;
  description?: ReactNode;
  busy?: boolean;
  children: ReactNode;
  className?: string;
  onOpenAutoFocus?: (e: Event) => void;
}) {
  const t = useT();
  const returnFocus = useReturnFocus(open);
  const block = (e: Event) => busy && e.preventDefault();
  return (
    <D.Root open={open} onOpenChange={(o) => (busy ? undefined : onOpenChange(o))}>
      <D.Portal>
        <D.Overlay className={overlay} />
        <D.Content
          className={cn(panel, className)}
          aria-busy={busy || undefined}
          onEscapeKeyDown={block}
          onPointerDownOutside={block}
          onInteractOutside={block}
          onOpenAutoFocus={onOpenAutoFocus}
          onCloseAutoFocus={returnFocus}
          {...(description ? {} : { "aria-describedby": undefined })}
        >
          <div className="flex items-start justify-between gap-4">
            <D.Title className="text-lg font-semibold">{title}</D.Title>
            <D.Close asChild>
              <Button variant="ghost" size="icon" aria-label={t("common.close")} disabled={busy} className="-mr-2 -mt-1">
                <X aria-hidden />
              </Button>
            </D.Close>
          </div>
          {description && <D.Description className="text-muted">{description}</D.Description>}
          {children}
        </D.Content>
      </D.Portal>
    </D.Root>
  );
}

/** Left drawer for the list column under 1100 px (design §4.3). */
export function Sheet({
  open,
  onOpenChange,
  title,
  children,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  children: ReactNode;
}) {
  const returnFocus = useReturnFocus(open);
  return (
    <D.Root open={open} onOpenChange={onOpenChange}>
      <D.Portal>
        <D.Overlay className={overlay} />
        <D.Content
          aria-describedby={undefined}
          onCloseAutoFocus={returnFocus}
          className="anim-sheet fixed inset-y-0 left-0 z-50 flex w-list max-w-[85vw] flex-col bg-sunken shadow-overlay"
        >
          <D.Title className="sr-only">{title}</D.Title>
          {children}
        </D.Content>
      </D.Portal>
    </D.Root>
  );
}

/** Design §12 `AlertDialog`: initial focus on Cancel (§5.5). */
export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  body,
  confirm,
  onConfirm,
  busy,
  confirmVariant = "destructive",
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: ReactNode;
  body: ReactNode;
  confirm: string;
  onConfirm: () => void;
  busy?: boolean;
  /** `secondary` when nothing is lost (archiving an agent, M2 5.3). */
  confirmVariant?: "destructive" | "secondary";
}) {
  const t = useT();
  const returnFocus = useReturnFocus(open);
  return (
    <A.Root open={open} onOpenChange={onOpenChange}>
      <A.Portal>
        <A.Overlay className={overlay} />
        <A.Content className={panel} aria-busy={busy || undefined} onCloseAutoFocus={returnFocus}>
          <A.Title className="text-lg font-semibold">{title}</A.Title>
          <A.Description className="text-muted">{body}</A.Description>
          <div className="flex justify-end gap-2">
            <A.Cancel asChild>
              <Button>{t("common.cancel")}</Button>
            </A.Cancel>
            <Button
              variant={confirmVariant}
              loading={busy}
              onClick={(e) => {
                e.preventDefault();
                onConfirm();
              }}
            >
              {confirm}
            </Button>
          </div>
        </A.Content>
      </A.Portal>
    </A.Root>
  );
}

