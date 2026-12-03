import { isRecord, isUint } from "./result-values";
import type { RemoteValue } from "./remote-protocol";

export type MySqlColumnType =
  | { type: "boolean" | "text" | "blob" | "date" | "dateTime" | "timestamp" | "json" }
  | { type: "integer" | "bigInt"; unsigned: boolean }
  | { type: "decimal"; precision: number; scale: number }
  | { type: "varchar" | "varbinary"; length: number };

export interface MySqlColumnDefinition {
  name: string;
  dataType: MySqlColumnType;
  nullable: boolean;
  autoIncrement: boolean;
}

type TableOptions = { charset: string | null; collation: string | null };

export type MySqlDdlChange =
  | ({ kind: "createDatabase" } & TableOptions)
  | ({ kind: "createTable"; columns: MySqlColumnDefinition[]; primaryKey: string[]; engine: "innoDb" | "myIsam" | "memory" } & TableOptions)
  | { kind: "renameTable"; newName: string }
  | { kind: "createView" | "replaceView"; selectSql: string }
  | { kind: "createTrigger"; triggerName: string; event: "beforeInsert" | "beforeUpdate"; column: string;
      value: { type: "null" } | { type: "integer" | "text"; value: string } }
  | { kind: "dropTable" | "dropView" | "dropTrigger" }
  | { kind: "addColumn"; column: MySqlColumnDefinition }
  | { kind: "renameColumn"; column: string; newName: string }
  | { kind: "dropColumn"; column: string }
  | { kind: "createIndex"; indexName: string; unique: boolean; columns: { name: string; descending: boolean }[] }
  | { kind: "dropIndex"; indexName: string }
  | { kind: "addForeignKey"; constraintName: string; columns: string[]; referencedNamespace: string; referencedTable: string;
      referencedColumns: string[]; onDelete: "restrict" | "cascade" | "setNull" | "noAction" }
  | { kind: "dropForeignKey"; constraintName: string };

export interface MySqlDdlRequest {
  namespace: string;
  name: string;
  expectedDefinition: string | null;
  change: MySqlDdlChange;
}

export interface MySqlDdlPlan {
  sql: string;
  affectedObject: string;
  implicitlyCommits: true;
  risk: "definitionChange" | "tableRewrite" | "dataLoss";
  recovery: string;
}

export type MySqlRowChange =
  | { kind: "insert"; values: Record<string, RemoteValue> }
  | { kind: "update"; original: RemoteValue[]; values: Record<string, RemoteValue> }
  | { kind: "delete"; original: RemoteValue[] };

export interface MySqlEditRequest {
  namespace: string;
  table: string;
  expectedDefinition: string;
  changes: MySqlRowChange[];
}

export interface MySqlEditSummary {
  inserted: number;
  updated: number;
  deleted: number;
}

export interface MySqlMutationCommands {
  plan_mysql_ddl: { args: { id: string; payload: string }; result: MySqlDdlPlan };
  apply_mysql_ddl: { args: { id: string; payload: string; confirmed: boolean }; result: MySqlDdlPlan };
  edit_mysql_table: { args: { id: string; payload: string }; result: MySqlEditSummary };
}

export function decodeMySqlDdlPlan(raw: unknown): MySqlDdlPlan {
  if (!isRecord(raw) || raw.implicitlyCommits !== true || typeof raw.sql !== "string" ||
    raw.sql.length > 256 * 1024 || typeof raw.affectedObject !== "string" ||
    typeof raw.recovery !== "string" || (raw.risk !== "definitionChange" && raw.risk !== "tableRewrite" && raw.risk !== "dataLoss")) {
    throw new Error("Invalid MySQL DDL plan");
  }
  return { sql: raw.sql, affectedObject: raw.affectedObject, implicitlyCommits: true, risk: raw.risk, recovery: raw.recovery };
}

export function decodeMySqlEditSummary(raw: unknown): MySqlEditSummary {
  if (!isRecord(raw) || !isUint(raw.inserted) || !isUint(raw.updated) || !isUint(raw.deleted) ||
    raw.inserted + raw.updated + raw.deleted > 64) {
    throw new Error("Invalid MySQL edit summary");
  }
  return { inserted: raw.inserted, updated: raw.updated, deleted: raw.deleted };
}
