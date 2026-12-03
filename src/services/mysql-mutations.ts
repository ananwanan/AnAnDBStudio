import { invokeIpc } from "./ipc";
import type { MySqlDdlRequest, MySqlEditRequest } from "./mysql-mutation-protocol";

export type * from "./mysql-mutation-protocol";

export const planMySqlDdl = (id: string, request: MySqlDdlRequest) =>
  invokeIpc("plan_mysql_ddl", { id, payload: JSON.stringify(request) });
export const applyMySqlDdl = (id: string, request: MySqlDdlRequest) =>
  invokeIpc("apply_mysql_ddl", { id, payload: JSON.stringify(request), confirmed: true });
export const editMySqlTable = (id: string, request: MySqlEditRequest) =>
  invokeIpc("edit_mysql_table", { id, payload: JSON.stringify(request) });
