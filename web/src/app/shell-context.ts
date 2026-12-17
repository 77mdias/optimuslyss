import { createContext, useContext, useEffect } from "react";

export type Shell = {
  /** Opens "Adicionar provedor"; with `providerId`, pastes the key of that provider again. */
  openAddProvider: (providerId?: string) => void;
  openLocalAddress: () => void;
  openShortcuts: () => void;
};

export const ShellCtx = createContext<Shell>({ openAddProvider() {}, openLocalAddress() {}, openShortcuts() {} });

export function useShell() {
  return useContext(ShellCtx);
}

/** Window title per screen: "{{page}} · Optimuslyss" (design §8). */
export function useTitle(page: string) {
  useEffect(() => {
    document.title = `${page} · Optimuslyss`;
  }, [page]);
}
