import { useEffect, useState, useSyncExternalStore } from "react";

interface Organization {
  group: string;
  favorite: boolean;
}

const KEY = "anandb.connection-organization.v1";
const EMPTY: Organization = { group: "", favorite: false };
const listeners = new Set<() => void>();

function readOrganization(): Readonly<Record<string, Organization>> {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw || raw.length > 32_768) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    return Object.fromEntries(Object.entries(parsed).slice(-100).filter(([id, entry]) =>
      /^[0-9a-f]{64}$/.test(id) && entry && typeof entry.group === "string" && entry.group.length <= 40 &&
      typeof entry.favorite === "boolean"));
  } catch { return {}; }
}

let entries = readOrganization();

async function storageId(path: string): Promise<string> {
  const bytes = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(path));
  return Array.from(new Uint8Array(bytes), byte => byte.toString(16).padStart(2, "0")).join("");
}

export async function organizeConnection(path: string, change: Partial<Organization>) {
  const id = await storageId(path);
  const next = { ...(entries[id] ?? EMPTY), ...change };
  next.group = next.group.trim().slice(0, 40);
  const draft = { ...entries };
  delete draft[id];
  if (next.group || next.favorite) draft[id] = next;
  const newest = Object.fromEntries(Object.entries(draft).slice(-100));
  localStorage.setItem(KEY, JSON.stringify(newest));
  entries = newest;
  listeners.forEach(listener => listener());
}

export function useConnectionOrganization(connections: readonly { path: string; id: string }[]) {
  const snapshot = useSyncExternalStore(listener => { listeners.add(listener); return () => { listeners.delete(listener); }; },
    () => entries, () => entries);
  const [lookup, setLookup] = useState<Readonly<Record<string, string>>>({});
  useEffect(() => {
    let cancelled = false;
    void Promise.all(connections.map(async connection => [connection.id, await storageId(connection.path)] as const))
      .then(keys => { if (!cancelled) setLookup(Object.fromEntries(keys)); })
      .catch(() => { if (!cancelled) setLookup({}); });
    return () => { cancelled = true; };
  }, [connections]);
  return (connectionId: string) => snapshot[lookup[connectionId]] ?? EMPTY;
}
