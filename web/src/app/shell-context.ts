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

let page = "";
let pending = 0;
const apply = () => {
  document.title = `${pending ? `(${pending}) ` : ""}${page} · Optimuslyss`;
};

/** Window title per screen: "{{page}} · Optimuslyss" (design §8), "(2) " first with pending approvals (M2 4.1). */
export function useTitle(title: string) {
  useEffect(() => {
    page = title;
    apply();
  }, [title]);
}

export function setTitlePending(count: number) {
  pending = count;
  apply();
}
