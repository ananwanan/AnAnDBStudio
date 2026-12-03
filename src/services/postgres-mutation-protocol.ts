import { isRecord, isUint } from "./result-values";
import type { RemoteSchemaColumn, RemoteValue } from "./remote-protocol";

export const postgresTypes = [
  "boolean", "smallint", "integer", "bigint", "numeric", "real", "doublePrecision", "text",
  "bytea", "uuid", "jsonb", "date", "time", "timestamp", "timestamptz",
] as const;
export type PostgresColumnType = typeof postgresTypes[number];
export interface PostgresColumn { name: string; columnType: PostgresColumnType; notNull: boolean }

export type PostgresChange =
  | { kind: "createSchema" | "dropSchema" }
  | { kind: "createTable"; table: string; columns: PostgresColumn[]; primaryKey: string[] }
  | { kind: "addColumn"; table: string; column: PostgresColumn }
  | { kind: "renameTable"; table: string; name: string }
  | { kind: "renameColumn"; table: string; column: string; name: string }
  | { kind: "dropColumn"; table: string; column: string }
  | { kind: "alterColumnType"; table: string; column: string; columnType: PostgresColumnType }
  | { kind: "setColumnNullability"; table: string; column: string; notNull: boolean }
  | { kind: "dropTable"; table: string }
  | { kind: "createIndex"; table: string; name: string; columns: string[]; unique: boolean }
  | { kind: "dropIndex" | "dropView" | "createSequence" | "dropSequence"; name: string }
  | { kind: "addPrimaryKey" | "addUnique"; table: string; name: string; columns: string[] }
  | { kind: "addForeignKey"; table: string; name: string; columns: string[]; targetNamespace: string; targetTable: string; targetColumns: string[] }
  | { kind: "dropConstraint"; table: string; name: string }
  | { kind: "createView" | "replaceView"; name: string; query: string };

export interface PostgresDdlRequest { namespace: string; change: PostgresChange }
export interface PostgresDdlPlan { sql: string; warnings: string[]; destructive: boolean; targetIdentity: string | null }
export type PostgresRowChange =
  | { kind: "insert"; values: Record<string, RemoteValue> }
  | { kind: "update"; original: RemoteValue[]; values: Record<string, RemoteValue> }
  | { kind: "delete"; original: RemoteValue[] };
export interface PostgresEditRequest {
  namespace: string;
  table: string;
  expectedDefinition: string;
  changes: PostgresRowChange[];
}
export interface PostgresEditSummary { inserted: number; updated: number; deleted: number }

export interface PostgresCommands {
  plan_postgres_ddl: { args: { id: string; payload: string }; result: PostgresDdlPlan };
  apply_postgres_ddl: { args: { id: string; payload: string; reviewed: string; confirmed: boolean }; result: PostgresDdlPlan };
  edit_postgres_table: { args: { id: string; payload: string }; result: PostgresEditSummary };
}

export function decodePostgresPlan(raw: unknown): PostgresDdlPlan {
  if (!isRecord(raw) || typeof raw.sql !== "string" || raw.sql.length > 262144 ||
      !Array.isArray(raw.warnings) || raw.warnings.length > 16 ||
      !raw.warnings.every(warning => typeof warning === "string") || typeof raw.destructive !== "boolean" ||
      !(raw.targetIdentity === null || typeof raw.targetIdentity === "string")) {
    throw new Error("Invalid PostgreSQL migration plan");
  }
  return { sql: raw.sql, warnings: raw.warnings, destructive: raw.destructive, targetIdentity: raw.targetIdentity };
}

export function decodePostgresEditSummary(raw: unknown): PostgresEditSummary {
  if (!isRecord(raw) || !isUint(raw.inserted) || !isUint(raw.updated) || !isUint(raw.deleted) ||
    raw.inserted + raw.updated + raw.deleted > 64) {
    throw new Error("Invalid PostgreSQL edit result");
  }
  return { inserted: raw.inserted, updated: raw.updated, deleted: raw.deleted };
}

export function postgresWritableType(column: RemoteSchemaColumn): Exclude<RemoteValue["type"], "null" | "opaque"> | undefined {
  const type = column.typeName.toLowerCase().replace(/\([^)]*\)/g, "").trim();
  if (["smallint", "integer", "bigint"].includes(type)) return "integer";
  if (["text", "character varying", "character", "name"].includes(type)) return "text";
  if (["real", "double precision"].includes(type)) return "real";
  if (type === "boolean") return "boolean";
  if (type === "numeric") return "decimal";
  if (type === "bytea") return "binary";
  if (type === "oid") return "unsignedInteger";
  if (["uuid", "json", "jsonb", "date", "time without time zone", "timestamp without time zone", "timestamp with time zone"].includes(type)) return "engineText";
  return undefined;
}
