import { invokeIpc } from "./ipc";
import type { FileKind, ToolRequest } from "./tool-protocol";

export function selectToolFile(mode: "input" | "output", kind: FileKind) {
  return invokeIpc("pick_sqlite_tool_file", { mode, kind });
}

export function startTool(id: string, request: ToolRequest, timeoutMs: number, confirmed: boolean) {
  return invokeIpc("start_sqlite_tool", { id, payload: JSON.stringify(request), timeoutMs, confirmed });
}

export function listTools() {
  return invokeIpc("list_sqlite_tools");
}

export function cancelTool(jobId: string) {
  return invokeIpc("cancel_sqlite_tool", { jobId });
}
