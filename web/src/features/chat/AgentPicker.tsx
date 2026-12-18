import * as Pop from "@radix-ui/react-popover";
import { Command } from "cmdk";
import { Check, ChevronDown } from "lucide-react";
import type { Agent } from "../../api/bindings";
import { sortAgents } from "../../core/core";
import { useT } from "../../i18n";
import { usePrefs } from "../../lib/prefs";
import { routePath } from "../../lib/router";
import { cn } from "../../lib/utils";
import { Button } from "../../components/ui/button";
import { popoverClass } from "../../components/ui/misc";
import { AgentAvatar } from "../../components/agent-avatar";

/**
 * Design 5.10.1 `AgentChip`: before the first message a button that opens the agent picker
 * (popover + cmdk, as the model picker); after it, the agent is fixed in the chat and the chip
 * links to the agent. Archived agents are not offered.
 */
export function AgentChip({
  agent,
  agents,
  fixed,
  onChange,
  open,
  onOpenChange,
}: {
  agent?: Agent;
  agents: Agent[];
  fixed: boolean;
  onChange: (id: string) => void;
  open: boolean;
  onOpenChange: (o: boolean) => void;
}) {
  const t = useT();
  const { lang } = usePrefs();
  if (!agent) return null;
  const face = (
    <>
      <AgentAvatar agent={agent} size={24} />
      <span className="max-w-40 truncate">{agent.name}</span>
    </>
  );
  if (fixed)
    return (
      <a
        href={`#${routePath({ page: "agents", id: agent.id })}`}
        aria-label={t("chat.agentLink", { agent: agent.name })}
        className="inline-flex h-control-sm shrink-0 items-center gap-1.5 rounded-md px-1.5 text-sm font-medium hover:bg-sunken"
      >
        {face}
      </a>
    );
  const choices = sortAgents(
    agents.filter((a) => !a.archived_at),
    lang,
  );
  const itemClass = "flex cursor-default items-center gap-2 rounded-sm px-2 py-1.5 data-[selected=true]:bg-sunken";
  return (
    <Pop.Root open={open} onOpenChange={onOpenChange}>
      <Pop.Trigger asChild>
        <Button size="sm" variant="ghost" aria-label={`${t("chat.agent.label")}: ${agent.name}`} className="shrink-0 gap-1.5 px-1.5">
          {face}
          <ChevronDown aria-hidden />
        </Button>
      </Pop.Trigger>
      <Pop.Portal>
        <Pop.Content align="start" sideOffset={6} className={cn(popoverClass, "w-80 max-w-[calc(100vw-32px)] p-0")}>
          <Command label={t("chat.agent.label")} className="flex flex-col">
            <Command.Input placeholder={t("chat.agent.search")} aria-label={t("chat.agent.search")} className="h-10 border-b border-border bg-transparent px-3 outline-none" />
            <Command.List className="max-h-80 overflow-y-auto p-1">
              <Command.Empty className="px-2 py-3 text-muted">{t("chat.agent.empty")}</Command.Empty>
              {choices.map((a) => (
                <Command.Item
                  key={a.id}
                  value={a.id}
                  keywords={[a.name, a.role ?? ""]}
                  onSelect={() => {
                    onChange(a.id);
                    onOpenChange(false);
                  }}
                  className={itemClass}
                >
                  <Check aria-hidden className={cn("size-4 shrink-0", a.id !== agent.id && "invisible")} />
                  <AgentAvatar agent={a} size={24} />
                  <span className="flex min-w-0 flex-col">
                    <span className="truncate">{a.name}</span>
                    {a.role && <span className="truncate text-xs text-muted">{a.role}</span>}
                  </span>
                </Command.Item>
              ))}
            </Command.List>
          </Command>
        </Pop.Content>
      </Pop.Portal>
    </Pop.Root>
  );
}
