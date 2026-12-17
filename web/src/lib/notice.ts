import { useSyncExternalStore } from "react";

/** One-shot banner handed from a dialog to the screen it navigates to ("Conectado. 3 modelos."). */
export type Notice = { tone: "success" | "info" | "danger"; text: string; providerId?: string };

let current: Notice | undefined;
const listeners = new Set<() => void>();

export function showNotice(n: Notice | undefined) {
  current = n;
  for (const l of listeners) l();
}

export function useNotice() {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => void listeners.delete(cb);
    },
    () => current,
  );
}
