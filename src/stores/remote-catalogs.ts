import { useSyncExternalStore } from "react";
import type { RemoteSchemaSnapshot } from "@/services/remote-protocol";

const CAPACITY = 8;
let catalogs: ReadonlyMap<string, RemoteSchemaSnapshot> = new Map();
const listeners = new Set<() => void>();

function publish(next: ReadonlyMap<string, RemoteSchemaSnapshot>) {
  catalogs = next;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

export function useRemoteCatalogs() {
  return useSyncExternalStore(subscribe, () => catalogs, () => catalogs);
}

export function recordRemoteCatalog(id: string, snapshot: RemoteSchemaSnapshot) {
  const next = new Map(catalogs);
  next.delete(id);
  next.set(id, snapshot);
  if (next.size > CAPACITY) {
    const oldest = next.keys().next();
    if (!oldest.done) next.delete(oldest.value);
  }
  publish(next);
}

export function forgetRemoteCatalog(id: string) {
  if (!catalogs.has(id)) return;
  const next = new Map(catalogs);
  next.delete(id);
  publish(next);
}
