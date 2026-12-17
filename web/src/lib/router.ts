import { useSyncExternalStore } from "react";
import { setPrefs } from "./prefs";

/**
 * Hash routes of design §4.2. shortcut: a 30-line hash router instead of TanStack Router
 * (ADR-02) to keep the idle memory down; upgrade when M2+ needs loaders or typed params.
 */
export type Route =
  | { page: "chat"; id?: string }
  | { page: "providers"; id?: string }
  | { page: "costs" }
  | { page: "settings" };

export function parseRoute(hash: string): Route {
  let page: string | undefined;
  let id: string | undefined;
  try {
    [page, id] = hash.replace(/^#\/?/, "").split("/").map(decodeURIComponent);
  } catch {
    return { page: "chat" }; // malformed percent-encoding
  }
  if (page === "providers") return { page, id: id || undefined };
  if (page === "costs" || page === "settings") return { page };
  return { page: "chat", id: id || undefined };
}

export function routePath(r: Route) {
  return `/${r.page}${"id" in r && r.id ? `/${encodeURIComponent(r.id)}` : ""}`;
}

function subscribe(cb: () => void) {
  addEventListener("hashchange", cb);
  return () => removeEventListener("hashchange", cb);
}

export function useRoute(): Route {
  return parseRoute(useSyncExternalStore(subscribe, () => location.hash));
}

export function navigate(r: Route, replace = false) {
  const path = routePath(r);
  setPrefs({ lastRoute: `/${r.page}` });
  if (replace) {
    history.replaceState(null, "", `#${path}`);
    dispatchEvent(new HashChangeEvent("hashchange"));
  } else {
    location.hash = path;
  }
}
