import { useSyncExternalStore } from "react";

/** Display preferences, kept in the interface's localStorage (plan D15). Never holds a secret. */
export type Theme = "system" | "light" | "dark";
export type Lang = "pt-BR" | "en";
export type Prefs = { theme: Theme; lang: Lang; dismissedLocalFound: boolean; lastRoute: string };

const KEY = "oly.prefs";

function systemLang(): Lang {
  const l = navigator.language.toLowerCase();
  if (l.startsWith("pt")) return "pt-BR";
  return "en";
}

function load(): Prefs {
  const base: Prefs = { theme: "system", lang: systemLang(), dismissedLocalFound: false, lastRoute: "/chat" };
  try {
    return { ...base, ...(JSON.parse(localStorage.getItem(KEY) ?? "{}") as Partial<Prefs>) };
  } catch {
    return base;
  }
}

let prefs = load();
const listeners = new Set<() => void>();

export function getPrefs() {
  return prefs;
}

export function setPrefs(patch: Partial<Prefs>) {
  prefs = { ...prefs, ...patch };
  localStorage.setItem(KEY, JSON.stringify(prefs));
  apply();
  for (const l of listeners) l();
}

/** Tests start each case from a clean slate. */
export function resetPrefs() {
  localStorage.removeItem(KEY);
  prefs = load();
  apply();
}

function subscribe(l: () => void) {
  listeners.add(l);
  return () => listeners.delete(l);
}

export function usePrefs() {
  return useSyncExternalStore(subscribe, getPrefs);
}

const dark = typeof matchMedia === "function" ? matchMedia("(prefers-color-scheme: dark)") : undefined;

/** Theme class and `<html lang>`; index.html runs the same theme rule before first paint. */
export function apply() {
  const isDark = prefs.theme === "dark" || (prefs.theme === "system" && !!dark?.matches);
  document.documentElement.classList.toggle("dark", isDark);
  document.documentElement.lang = prefs.lang;
}

dark?.addEventListener?.("change", apply);
