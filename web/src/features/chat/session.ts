import type { ModelRef } from "../../api/bindings";
import { pendingTurns } from "../../core/pending";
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

/** Tests start from a clean session. */
export function resetSession() {
  drafts.clear();
  pendingTurns.clear();
  lastModel = undefined;
}
