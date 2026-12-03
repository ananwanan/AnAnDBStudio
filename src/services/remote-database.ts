import { recordRemoteCatalog } from "@/stores/remote-catalogs";
import { invokeIpc } from "./ipc";
import type { RemoteBrowseRequest, RemoteConnectionRequest, RemoteQueryRequest, RemoteSchemaObject, RemoteSchemaSyncRequest } from "./remote-protocol";

import type { SshRequest } from "./ssh-connections";

export type * from "./remote-protocol";

export const openRemoteConnection = (request: RemoteConnectionRequest, ssh?: SshRequest) =>
  invokeIpc("open_remote_connection", ssh ? { request, ssh } : { request });
export const testRemoteConnection = (request: RemoteConnectionRequest, ssh?: SshRequest) =>
  invokeIpc("test_remote_connection", ssh ? { request, ssh } : { request });
export const listRemoteConnections = () => invokeIpc("list_remote_connections");
export const closeRemoteConnection = (id: string) => invokeIpc("close_remote_connection", { id });
export const previewRemoteSchemaSync = (request: RemoteSchemaSyncRequest) => invokeIpc("preview_remote_schema_sync", { request });
export async function getRemoteSchema(id: string) {
  const catalog = await invokeIpc("get_remote_schema", { id });
  recordRemoteCatalog(id, catalog);
  return catalog;
}
export const getRemoteDefinition = (id: string, object: RemoteSchemaObject) =>
  invokeIpc("get_remote_definition", { id, namespace: object.namespace, kind: object.kind, name: object.name });
export const startRemoteQuery = (id: string, request: RemoteQueryRequest) => invokeIpc("start_remote_query", { id, request });
export const pollRemoteQuery = (id: string, job: string) => invokeIpc("poll_remote_query", { id, job });
export const cancelRemoteQuery = (id: string, job: string) => invokeIpc("cancel_remote_query", { id, job });
export const getRemoteResultPage = (id: string, job: string, set: number, offset: number, limit: number) =>
  invokeIpc("get_remote_result_page", { id, job, set, offset, limit });
export const browseRemoteTable = (id: string, request: RemoteBrowseRequest) => invokeIpc("browse_remote_table", { id, request });
