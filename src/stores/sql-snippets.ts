import { useSyncExternalStore } from "react";

export interface SqlSnippet {
  id: string;
  name: string;
  sql: string;
  favorite: boolean;
}
const STORAGE_KEY = "anandb.user-sql-snippets.v1";
const MAX_ENTRIES = 100;
const MAX_SNIPPET = 16_384;
const MAX_STORAGE = 256 * 1024;
const listeners = new Set<() => void>();

function readSnippets(): SqlSnippet[] {
  if (typeof localStorage === "undefined") return [];
  try {
    const data = localStorage.getItem(STORAGE_KEY);
    if (!data || data.length > MAX_STORAGE) return [];
    const entries: unknown = JSON.parse(data);
    if (!Array.isArray(entries) || entries.length > MAX_ENTRIES) return [];
    const ids = new Set<string>();
    return entries.filter((entry): entry is SqlSnippet => {
      if (!entry || typeof entry.id !== "string" || ids.has(entry.id) ||
        typeof entry.name !== "string" || entry.name.length > 80 || typeof entry.favorite !== "boolean" ||
        typeof entry.sql !== "string" || entry.sql.length > MAX_SNIPPET) return false;
      ids.add(entry.id);
      return true;
    });
  } catch { return []; }
}

let snippets = readSnippets();
function publish(entries: SqlSnippet[]) {
  const data = JSON.stringify(entries);
  if (entries.length > MAX_ENTRIES || data.length > MAX_STORAGE) throw new Error("SQL 片段存储已达到上限。");
  localStorage.setItem(STORAGE_KEY, data);
  snippets = entries;
  listeners.forEach(listener => listener());
}

export function useSqlSnippets() {
  return useSyncExternalStore(listener => { listeners.add(listener); return () => { listeners.delete(listener); }; },
    () => snippets, () => snippets);
}

export function saveSqlSnippet(name: string, sql: string) {
  const trimmed = name.trim();
  if (!trimmed || trimmed.length > 80 || !sql.trim() || sql.length > MAX_SNIPPET) {
    throw new Error("请填写 1–80 字符的名称和不超过 16 Ki 字符的 SQL。");
  }
  publish([...snippets, { id: crypto.randomUUID(), name: trimmed, sql, favorite: false }]);
}

export function toggleSnippetFavorite(id: string) {
  publish(snippets.map(entry => entry.id === id ? { ...entry, favorite: !entry.favorite } : entry));
}

export function removeSqlSnippet(id: string) {
  publish(snippets.filter(entry => entry.id !== id));
}
