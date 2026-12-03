import { invokeIpc } from "./ipc";
import type { WorkbenchFileFormat } from "./ipc-contract";

export function saveWorkbenchFile(format: WorkbenchFileFormat, data: string) {
  return invokeIpc("save_workbench_file", { format, data });
}

export function openSqlDocument() {
  return invokeIpc("open_sql_document");
}
