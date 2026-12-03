import { invokeIpc } from "./ipc";

export interface SchemaSyncPreview {
  sql: string;
  needsReview: string[];
  destructive: boolean;
  sourceVersion: number;
  targetVersion: number;
}

export function decodeSchemaSyncPreview(value: unknown): SchemaSyncPreview {
  if (!value || typeof value !== "object" || !("sql" in value) || typeof value.sql !== "string" ||
    new TextEncoder().encode(value.sql).length > 256 * 1024 ||
    !("needsReview" in value) || !Array.isArray(value.needsReview) || value.needsReview.length > 4096 ||
    !value.needsReview.every(item => typeof item === "string") ||
    !("destructive" in value) || typeof value.destructive !== "boolean" ||
    !("sourceVersion" in value) || typeof value.sourceVersion !== "number" || !Number.isSafeInteger(value.sourceVersion) ||
    !("targetVersion" in value) || typeof value.targetVersion !== "number" || !Number.isSafeInteger(value.targetVersion)) {
    throw new Error("Invalid SQLite synchronization preview");
  }
  return {
    sql: value.sql, needsReview: value.needsReview,
    destructive: value.destructive, sourceVersion: value.sourceVersion, targetVersion: value.targetVersion,
  };
}

export function previewSqliteSchemaSync(sourceId: string, targetId: string, includeIndexRemovals: boolean) {
  return invokeIpc("preview_sqlite_schema_sync", { sourceId, targetId, includeIndexRemovals });
}
