import { invokeIpc } from "./ipc";
import type { RemoteExportFormat } from "./remote-protocol";

export function exportRemoteResult(id: string, job: string, set: number, format: RemoteExportFormat, spreadsheetSafe: boolean) {
  return invokeIpc("export_remote_result", { id, job, set, format, spreadsheetSafe });
}
