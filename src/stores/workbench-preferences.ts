import { useSyncExternalStore } from "react";

export type Language = "zh-CN" | "en";
export type CommandShortcut = "shift-p" | "k" | "disabled";

interface Preferences {
  language: Language;
  commandShortcut: CommandShortcut;
}
const KEY = "anandb.workbench.preferences.v1";
const listeners = new Set<() => void>();

function readPreferences(): Preferences {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw || raw.length > 1024) return { language: "zh-CN", commandShortcut: "shift-p" };
    const saved = JSON.parse(raw);
    return {
      language: saved?.language === "en" ? "en" : "zh-CN",
      commandShortcut: saved?.commandShortcut === "k" || saved?.commandShortcut === "disabled" ? saved.commandShortcut : "shift-p",
    };
  } catch { return { language: "zh-CN", commandShortcut: "shift-p" }; }
}

let preferences = readPreferences();

export function useWorkbenchPreferences() {
  return useSyncExternalStore(listener => { listeners.add(listener); return () => { listeners.delete(listener); }; },
    () => preferences, () => preferences);
}

export function setWorkbenchPreferences(changes: Partial<Preferences>) {
  preferences = { ...preferences, ...changes };
  let saved = true;
  try { localStorage.setItem(KEY, JSON.stringify(preferences)); } catch { saved = false; }
  listeners.forEach(listener => listener());
  return saved;
}
