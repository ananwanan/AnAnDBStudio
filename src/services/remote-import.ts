import { invokeIpc } from "./ipc";

export function previewRemoteImport(id: string, namespace: string, table: string) {
  return invokeIpc("preview_remote_jsonl", { id, namespace, table });
}

export function applyRemoteImport(id: string, previewId: string, confirmed: boolean) {
  return invokeIpc("apply_remote_jsonl", { id, previewId, confirmed });
}
