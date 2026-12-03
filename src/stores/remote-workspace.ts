import { forgetRemoteCatalog } from "./remote-catalogs";
import { useSyncExternalStore } from "react";
import { closeRemoteConnection, listRemoteConnections, openRemoteConnection } from "@/services/remote-database";
import type { RemoteConnection, RemoteConnectionRequest } from "@/services/remote-protocol";
import type { SshRequest } from "@/services/ssh-connections";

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

export async function addRemoteConnection(request: RemoteConnectionRequest, ssh?: SshRequest) {
  const connection = await openRemoteConnection(request, ssh);
  publish([...connections.filter(item => item.id !== connection.id), connection]);
}

export async function disconnectRemote(id: string) {
  await closeRemoteConnection(id);
  forgetRemoteCatalog(id);
  publish(connections.filter(connection => connection.id !== id));
}

const schemaListeners = new Set<(id: string) => void>();

export function subscribeRemoteSchemaChanged(listener: (id: string) => void) {
  schemaListeners.add(listener);
  return () => { schemaListeners.delete(listener); };
}

export function notifyRemoteSchemaChanged(id: string) {
  for (const listener of schemaListeners) listener(id);
}
