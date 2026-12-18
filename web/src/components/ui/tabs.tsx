import { useEffect, useRef, type KeyboardEvent, type ReactNode } from "react";
import { cn } from "../../lib/utils";

export type TabItem<T extends string> = { id: T; label: string; dirty?: boolean };

export const tabId = (base: string, id: string) => `${base}-tab-${id}`;
export const panelId = (base: string, id: string) => `${base}-panel-${id}`;

/**
 * Design M2 4.2 `Tabs`, by hand (no `@radix-ui/react-tabs`): ←/→ move focus, Home/End go to the
 * ends, Enter/Space activate (manual activation, so passing over a tab loads nothing). Under 720 px
 * the list scrolls and the active tab stays in view. `dirtyLabel` is read after a tab with unsaved changes.
 */
export function Tabs<T extends string>({
  base,
  label,
  items,
  value,
  onSelect,
  dirtyLabel,
}: {
  base: string;
  label: string;
  items: TabItem<T>[];
  value: T;
  onSelect: (id: T) => void;
  dirtyLabel?: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    ref.current?.querySelector<HTMLElement>("[aria-selected=true]")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [value]);

  function onKey(e: KeyboardEvent<HTMLDivElement>) {
    const tabs = [...e.currentTarget.querySelectorAll<HTMLElement>("[role=tab]")];
    const at = tabs.indexOf(document.activeElement as HTMLElement);
    if (at < 0) return;
    const next = { ArrowRight: at + 1, ArrowLeft: at - 1, Home: 0, End: tabs.length - 1 }[e.key];
    if (next === undefined) return;
    e.preventDefault();
    tabs[(next + tabs.length) % tabs.length]?.focus();
  }

  return (
    <div ref={ref} role="tablist" aria-label={label} onKeyDown={onKey} className="flex shrink-0 gap-1 overflow-x-auto overflow-y-hidden border-b border-border">
      {items.map((it) => {
        const active = it.id === value;
        return (
          <button
            key={it.id}
            type="button"
            role="tab"
            id={tabId(base, it.id)}
            aria-selected={active}
            aria-controls={panelId(base, it.id)}
            tabIndex={active ? 0 : -1}
            onClick={() => onSelect(it.id)}
            className={cn(
              "-mb-px shrink-0 whitespace-nowrap border-b-2 px-3 py-2 text-base",
              active ? "border-primary font-medium text-foreground" : "border-transparent text-muted hover:text-foreground",
            )}
          >
            {it.label}
            {it.dirty && (
              <>
                <span aria-hidden> •</span>
                <span className="sr-only">, {dirtyLabel}</span>
              </>
            )}
          </button>
        );
      })}
    </div>
  );
}

export function TabPanel({ base, id, children, className }: { base: string; id: string; children: ReactNode; className?: string }) {
  return (
    <div role="tabpanel" id={panelId(base, id)} aria-labelledby={tabId(base, id)} tabIndex={0} className={className}>
      {children}
    </div>
  );
}
