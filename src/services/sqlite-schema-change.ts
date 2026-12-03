import { invokeIpc } from "./ipc";
import type { SchemaChange, SchemaChangePlan } from "./ipc-contract";

export function planSchemaChange(id: string, change: SchemaChange): Promise<SchemaChangePlan> {
  return invokeIpc("plan_sqlite_schema_change", { id, payload: JSON.stringify(change) });
}

export function commitSchemaChange(id: string, operationId: string, change: SchemaChange, expectedVersion: number) {
  return invokeIpc("commit_sqlite_schema_change", {
    id, operationId, payload: JSON.stringify(change), expectedVersion,
  });
}

export function cancelSchemaChange(id: string, operationId: string) {
  return invokeIpc("cancel_sqlite_edit", { id, operationId });
}
