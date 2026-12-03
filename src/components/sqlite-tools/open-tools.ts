import type { DockApi } from "@/lib/dock-layout";
import type { TableRequest } from "@/services/browse-protocol";

export type ExportSource =
  | { kind: "table"; table: TableRequest; columns: string[] }
  | { kind: "result"; sessionId: string; columns: string[] };

export function openSqliteTools(api: DockApi, connectionId: string, source?: ExportSource) {
  const key = source?.kind === "result" ? "result" : source?.kind === "table" ? "table" : "connection";
  const id = `sqlite-tools-${connectionId}-${key}`;
  const existing = api.getPanel(id);
  if (existing) {
    existing.api.updateParameters({ connectionId, source });
    existing.api.setActive();
    return;
  }
  const reference = api.activePanel?.id;
  api.addPanel({
    id, title: "SQLite 工具", component: "sqlite-tools", params: { connectionId, source },
    ...(reference ? { position: { referencePanel: reference, direction: reference === "explorer" ? "right" : "within" } } : {}),
  });
}
