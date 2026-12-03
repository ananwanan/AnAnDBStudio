import type { RemoteImportPreview } from "./remote-import-protocol";
import { isRecord, isUint } from "./result-values";
import type { SshRequest } from "./ssh-connections";

export type RemoteDialect = "postgresql" | "mysql" | "mariadb";
export interface RemoteConfig {
  host: string;
  port: number;
  database: string;
  username: string;
  tls: boolean;
  connectTimeoutMs: number;
}
export interface RemoteConnectionRequest {
  dialect: RemoteDialect;
  config: RemoteConfig;
  password: string | null;
  rememberPassword: boolean;
  useSavedPassword: boolean;
}
export interface RemoteConnection {
  id: string;
  config: RemoteConfig;
  connected: boolean;
  info: {
    dialect: RemoteDialect;
    version: string;
    database: string;
    capabilities: {
      query: boolean;
      browse: boolean;
      transactions: boolean;
      editableRows: boolean;
      schemaDesigner: boolean;
      explain: boolean;
    };
  };
}

export type RemoteSchemaKind =
  | "table" | "view" | "materialized_view" | "index" | "sequence" | "trigger"
  | "function" | "procedure" | "enum" | "domain" | "constraint" | "extension" | "event";
export interface RemoteSchemaColumn {
  name: string;
  typeName: string;
  nullable: boolean;
  primaryKeyPosition: number | null;
  defaultSql: string | null;
}
export interface RemoteForeignKey {
  name: string;
  targetNamespace: string;
  targetTable: string;
  sourceColumns: string[];
  targetColumns: string[];
}
export interface RemoteSchemaObject {
  namespace: string;
  name: string;
  kind: RemoteSchemaKind;
  definition: string | null;
  parent: string | null;
  columns: RemoteSchemaColumn[];
  foreignKeys: RemoteForeignKey[];
  attributes?: Record<string, string>;
}
export interface RemoteSchemaSnapshot {
  namespaces: string[];
  objects: RemoteSchemaObject[];
}

export type RemoteValue =
  | { type: "null" }
  | { type: "boolean"; value: boolean }
  | { type: "integer" | "unsignedInteger" | "decimal" | "real" | "binary" | "text" | "engineText" | "opaque"; value: string };
export interface RemoteColumn { name: string; typeName: string }
export interface RemoteResultPage { rows: RemoteValue[][]; nextOffset: number | null }
export interface RemoteTablePage { columns: RemoteColumn[]; result: RemoteResultPage }
export interface RemoteResultSummary {
  columns: RemoteColumn[];
  totalRows: number;
  affectedRows: string | null;
  complete: boolean;
}
export interface RemoteQueryError {
  kind: string;
  message: string;
  sqlState: string | null;
  position: number | null;
}
export interface RemoteJobStatus {
  id: string;
  running: boolean;
  elapsedMs: number;
  results: RemoteResultSummary[];
  error: RemoteQueryError | null;
}
export interface RemoteQueryRequest { sql: string; timeoutMs: number; script: boolean }
export interface RemoteBrowseRequest {
  namespace: string;
  table: string;
  offset: number;
  limit: number;
  sort: { column: string; descending: boolean } | null;
  filter: { column: string; value: string | null } | null;
}

export type RemoteExportFormat = "csv" | "tsv" | "json" | "jsonLines";
export interface RemoteSchemaSyncRequest {
  sourceId: string;
  targetId: string;
  sourceNamespace: string;
  targetNamespace: string;
  objectName: string;
}

export interface RemoteSchemaSyncPreview {
  sql: string;
  transactional: boolean;
  warnings: string[];
}

export interface RemoteCommands {
  export_remote_result: {
    args: { id: string; job: string; set: number; format: RemoteExportFormat; spreadsheetSafe: boolean };
    result: number | null;
  };
  open_remote_connection: { args: { request: RemoteConnectionRequest; ssh?: SshRequest }; result: RemoteConnection };
  test_remote_connection: { args: { request: RemoteConnectionRequest; ssh?: SshRequest }; result: RemoteConnection };
  list_remote_connections: { args: undefined; result: RemoteConnection[] };
  close_remote_connection: { args: { id: string }; result: void };
  preview_remote_schema_sync: { args: { request: RemoteSchemaSyncRequest }; result: RemoteSchemaSyncPreview };
  get_remote_schema: { args: { id: string }; result: RemoteSchemaSnapshot };
  get_remote_definition: { args: { id: string; namespace: string; kind: RemoteSchemaKind; name: string }; result: string | null };
  start_remote_query: { args: { id: string; request: RemoteQueryRequest }; result: string };
  poll_remote_query: { args: { id: string; job: string }; result: RemoteJobStatus };
  cancel_remote_query: { args: { id: string; job: string }; result: void };
  get_remote_result_page: { args: { id: string; job: string; set: number; offset: number; limit: number }; result: RemoteResultPage };
  browse_remote_table: { args: { id: string; request: RemoteBrowseRequest }; result: RemoteTablePage };
  preview_remote_jsonl: { args: { id: string; namespace: string; table: string }; result: RemoteImportPreview | null };
  apply_remote_jsonl: { args: { id: string; previewId: string; confirmed: boolean }; result: number };
}

const text = (value: unknown): value is string => typeof value === "string" && value.length <= 131072;
const optionalText = (value: unknown): value is string | null => value === null || text(value);
const textList = (value: unknown) => Array.isArray(value) && value.length <= 2048 && value.every(text);
const optionalUint = (value: unknown) => value === null || isUint(value);
const KINDS = new Set<string>(["table", "view", "materialized_view", "index", "sequence", "trigger", "function", "procedure", "enum", "domain", "constraint", "extension", "event"]);

function invalid(): never { throw new Error("Invalid remote database response"); }

export function decodeRemoteConnection(value: unknown): RemoteConnection {
  if (!isRecord(value) || !text(value.id) || typeof value.connected !== "boolean" ||
    !isRecord(value.config) || !isRecord(value.info) || !isRecord(value.info.capabilities)) invalid();
  const config = value.config;
  const info = value.info;
  if (![config.host, config.database, config.username, info.database, info.version].every(text) ||
    !isUint(config.port) || config.port > 65535 || !isUint(config.connectTimeoutMs) ||
    typeof config.tls !== "boolean" || !["postgresql", "mysql", "mariadb"].includes(String(info.dialect)) ||
    !["query", "browse", "transactions", "editableRows", "schemaDesigner", "explain"].every(
      key => typeof (info.capabilities as Record<string, unknown>)[key] === "boolean",
    )) invalid();
  return value as unknown as RemoteConnection;
}

function validColumns(raw: unknown) {
  return Array.isArray(raw) && raw.length <= 2048 &&
    raw.every(column => isRecord(column) && text(column.name) && text(column.typeName));
}

export function decodeRemoteSchema(raw: unknown): RemoteSchemaSnapshot {
  if (!isRecord(raw) || !textList(raw.namespaces) || !Array.isArray(raw.objects) || raw.objects.length > 2048) invalid();
  let details = 0;
  for (const object of raw.objects) {
    if (!isRecord(object) || !text(object.name) || !text(object.namespace) ||
      typeof object.kind !== "string" || !KINDS.has(object.kind) ||
      !optionalText(object.parent) || !optionalText(object.definition) ||
      !Array.isArray(object.columns) || !Array.isArray(object.foreignKeys)) invalid();
    details += object.columns.length + object.foreignKeys.length;
    if (details > 32768 || !object.columns.every(column => isRecord(column) && text(column.name) &&
      text(column.typeName) && typeof column.nullable === "boolean" &&
      optionalUint(column.primaryKeyPosition) && optionalText(column.defaultSql)) ||
      !object.foreignKeys.every(key => isRecord(key) && text(key.name) && text(key.targetNamespace) &&
        text(key.targetTable) && textList(key.sourceColumns) && textList(key.targetColumns)) ||
      (object.attributes !== undefined && (!isRecord(object.attributes) || !Object.values(object.attributes).every(text)))) invalid();
  }
  return raw as unknown as RemoteSchemaSnapshot;
}

function validValue(value: unknown) {
  if (!isRecord(value)) return false;
  if (value.type === "null") return true;
  if (value.type === "boolean") return typeof value.value === "boolean";
  return ["integer", "unsignedInteger", "decimal", "real", "binary", "text", "engineText", "opaque"]
    .includes(String(value.type)) && text(value.value);
}

export function decodeRemotePage(raw: unknown): RemoteResultPage {
  if (!isRecord(raw) || !optionalUint(raw.nextOffset) || !Array.isArray(raw.rows) || raw.rows.length > 100 ||
    !raw.rows.every(row => Array.isArray(row) && row.length <= 2048 && row.every(validValue))) invalid();
  return raw as unknown as RemoteResultPage;
}

export function decodeRemoteTablePage(raw: unknown): RemoteTablePage {
  if (!isRecord(raw) || !validColumns(raw.columns)) invalid();
  const result = decodeRemotePage(raw.result);
  return { columns: raw.columns as RemoteColumn[], result };
}

export function decodeRemoteDefinition(raw: unknown): string | null {
  if (!optionalText(raw)) invalid();
  return raw;
}

export function decodeRemoteJob(raw: unknown): RemoteJobStatus {
  if (!isRecord(raw) || !text(raw.id) || typeof raw.running !== "boolean" || !isUint(raw.elapsedMs) ||
    !Array.isArray(raw.results) || raw.results.length > 32 ||
    !raw.results.every(result => isRecord(result) && validColumns(result.columns) &&
      isUint(result.totalRows) && optionalText(result.affectedRows) && typeof result.complete === "boolean")) invalid();
  const error = raw.error;
  if (error !== null && (!isRecord(error) || !text(error.kind) || !text(error.message) ||
    !optionalText(error.sqlState) || !optionalUint(error.position))) invalid();
  return raw as unknown as RemoteJobStatus;
}


export function decodeRemoteSchemaSyncPreview(value: unknown): RemoteSchemaSyncPreview {
  if (!isRecord(value) || typeof value.sql !== "string" || new TextEncoder().encode(value.sql).length > 256 * 1024 ||
    typeof value.transactional !== "boolean" || !Array.isArray(value.warnings) || value.warnings.length > 16 ||
    !value.warnings.every(item => typeof item === "string" && item.length <= 512)) invalid();
  return { sql: value.sql, transactional: value.transactional, warnings: value.warnings };
}
