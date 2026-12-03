import { invokeIpc } from "./ipc";
import type { PostgresDdlPlan, PostgresDdlRequest, PostgresEditRequest } from "./postgres-mutation-protocol";

export const previewPostgresDdl = (id: string, request: PostgresDdlRequest) =>
  invokeIpc("plan_postgres_ddl", { id, payload: JSON.stringify(request) });
export const applyPostgresDdl = (id: string, request: PostgresDdlRequest, reviewed: PostgresDdlPlan) =>
  invokeIpc("apply_postgres_ddl", { id, payload: JSON.stringify(request), reviewed: JSON.stringify(reviewed), confirmed: true });
export const editPostgresTable = (id: string, request: PostgresEditRequest) =>
  invokeIpc("edit_postgres_table", { id, payload: JSON.stringify(request) });
