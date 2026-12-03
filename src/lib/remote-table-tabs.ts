import type { RemoteSchemaObject } from "@/services/remote-database";
import type { DockApi } from "./dock-layout";

export function openRemoteTablePanel(api: DockApi, connectionId: string, object: RemoteSchemaObject) {
  const existing = api.panels.find(panel => panel.id.startsWith("remote-table-") &&
    panel.params?.connectionId === connectionId && panel.params.namespace === object.namespace &&
    panel.params.table === object.name);
  if (existing) {
    existing.api.setActive();
    return;
  }
  api.addPanel({
    id: `remote-table-${crypto.randomUUID()}`, component: "remote-table", tabComponent: "data-tab", title: object.name,
    params: { connectionId, namespace: object.namespace, table: object.name, object },
    position: { referencePanel: api.getPanel("explorer")?.id ?? api.activePanel?.id, direction: "right" },
  });
}
