import type { Message } from "../api/bindings";

/**
 * Turns sent from this window and not yet in `chat.history`, by task id. They survive the
 * remount from "new chat" to the created thread, so the reply streams without a gap.
 */
export const pendingTurns = new Map<string, { threadId: string; user?: Message; agent: Message }>();

/** History plus the pending turns of the thread that history does not have yet. */
export function withPending(history: Message[], threadId: string | undefined): Message[] {
  const out = [...history];
  for (const [taskId, p] of pendingTurns) {
    if (p.threadId !== threadId || history.some((m) => m.turn?.task_id === taskId)) continue;
    if (p.user && !history.some((m) => m.id === p.user?.id)) out.push(p.user);
    out.push(p.agent);
  }
  return out;
}
