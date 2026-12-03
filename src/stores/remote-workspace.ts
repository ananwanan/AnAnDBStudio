import { useSyncExternalStore } from "react";
import { closeRemoteConnection, listRemoteConnections, openRemoteConnection } from "@/services/remote-database";
import type { RemoteConnection, RemoteConnectionRequest } from "@/services/remote-protocol";

const listeners = new Set<() => void>();
let connections: readonly RemoteConnection[] = [];
let revision = 0;

function publish(next: readonly RemoteConnection[]) {
  connections = next;
  revision++;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

export function useRemoteConnections() {
  return useSyncExternalStore(subscribe, () => connections, () => connections);
}

export async function refreshRemoteConnections() {
  const before = revision;
  const next = await listRemoteConnections();
  if (before === revision) publish(next);
}

export async function addRemoteConnection(request: RemoteConnectionRequest) {
  const connection = await openRemoteConnection(request);
  publish([...connections.filter(item => item.id !== connection.id), connection]);
}

export async function disconnectRemote(id: string) {
  await closeRemoteConnection(id);
  publish(connections.filter(connection => connection.id !== id));
}
