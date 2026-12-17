import type { Message, ModelRef } from "../../api/bindings";
import { navigate } from "../../lib/router";

/**
 * Session memory of the chat screen (design §5.6.4): drafts per thread and the last model
 * chosen, which becomes the default of the next new chat. Memory only, never disk.
 */
export const drafts = new Map<string, string>();
let lastModel: ModelRef | undefined;

export function getLastModel() {
  return lastModel;
}

export function setLastModel(ref: ModelRef) {
  lastModel = ref;
}

/** "Começar conversa" from a provider: a new chat with that model. */
export function startChatWith(ref: ModelRef) {
  lastModel = ref;
  navigate({ page: "chat" });
}

/**
 * Turns sent from this window and not yet in `chat.history`, by task id. They survive the
 * remount from "new chat" to the created thread, so the reply streams without a gap.
 */
export const pendingTurns = new Map<string, { threadId: string; user: Message; agent: Message }>();

/** History plus the pending turns of the thread that history does not have yet. */
export function withPending(history: Message[], threadId: string | undefined): Message[] {
  const out = [...history];
  for (const [taskId, p] of pendingTurns) {
    if (p.threadId !== threadId || history.some((m) => m.turn?.task_id === taskId)) continue;
    if (!history.some((m) => m.id === p.user.id)) out.push(p.user);
    out.push(p.agent);
  }
  return out;
}

/** Tests start from a clean session. */
export function resetSession() {
  drafts.clear();
  pendingTurns.clear();
  lastModel = undefined;
}
