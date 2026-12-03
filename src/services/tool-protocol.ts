import type { TableRequest } from "./browse-protocol";
import { isRecord, isUint } from "./result-values";

export type RecordFormat = "csv" | "tsv" | "json" | "jsonLines";
export type FileKind = RecordFormat | "sql" | "database";
export type Encoding = "utf8" | "utf8Bom" | "latin1";
export type Quote = "double" | "single";
export type Escape = "doubleQuote" | "backslash";

export interface RecordOptions {
  format: RecordFormat;
  encoding: Encoding;
  delimiter?: string;
  nullToken: string;
  header: boolean;
  spreadsheetSafe: boolean;
  quote: Quote;
  escape: Escape;
}

export type Maintenance = "statistics" | "integrityCheck" | "quickCheck" | "foreignKeyCheck" | "vacuum" | "analyze" | "optimize";
export type DumpMode = "structure" | "data" | "all";
export type Conflict = "abort" | "ignore";

export type ToolRequest =
  | { kind: "maintenance"; operation: Maintenance }
  | { kind: "backup" | "restore" | "importSql"; file: string }
  | { kind: "dump"; file: string; tables: string[]; mode: DumpMode }
  | { kind: "exportTable"; file: string; table: TableRequest; columns: number[]; options: RecordOptions }
  | { kind: "exportResult"; file: string; sessionId: string; columns: number[]; options: RecordOptions }
  | { kind: "importRecords"; file: string; table: string; columns: string[]; conflict: Conflict; options: RecordOptions; preview: boolean };

export interface ToolFile {
  id: string;
  name: string;
}

const status = ["queued", "running", "completed", "cancelled", "timedOut", "failed"] as const;
const kinds = ["maintenance", "backup", "restore", "exportRecords", "preview", "importRecords", "dump", "importSql"] as const;

export interface ToolTask {
  id: string;
  connectionId: string;
  kind: typeof kinds[number];
  status: typeof status[number];
  unit: "rows" | "pages" | "bytes";
  processed: number;
  total: number | null;
  output: null | { rows: number; skipped: number; columns: string[]; details: string[][] };
  error: null | { code: string; message: string; row: number | null; byteOffset: number | null };
}

function invalid(): never {
  throw new Error("Invalid SQLite tool IPC response");
}

export function decodeToolId(raw: unknown): string {
  if (typeof raw !== "string" || !/^\d{1,20}$/.test(raw)) invalid();
  return raw;
}

export function decodeToolFile(raw: unknown): ToolFile | null {
  if (raw === null) return null;
  if (!isRecord(raw) || typeof raw.name !== "string" || raw.name.length > 8192) invalid();
  return { id: decodeToolId(raw.id), name: raw.name };
}

function stringArray(value: unknown, limit: number) {
  return Array.isArray(value) && value.length <= limit &&
    value.every(item => typeof item === "string" && item.length <= 8192);
}

export function decodeTools(raw: unknown): ToolTask[] {
  if (!Array.isArray(raw) || raw.length > 40) invalid();
  for (const task of raw) {
    if (!isRecord(task) ||
      !kinds.includes(task.kind as typeof kinds[number]) || !status.includes(task.status as typeof status[number]) ||
      typeof task.connectionId !== "string" || !["rows", "pages", "bytes"].includes(String(task.unit)) ||
      !isUint(task.processed) || (task.total !== null && !isUint(task.total))) invalid();
    decodeToolId(task.id);
    const output = task.output;
    if (output !== null && (
      !isRecord(output) || !isUint(output.rows) || !isUint(output.skipped) || !stringArray(output.columns, 64) ||
      !Array.isArray(output.details) || output.details.length > 102 || !output.details.every(row => stringArray(row, 64))
    )) invalid();
    const error = task.error;
    if (error !== null && (
      !isRecord(error) || typeof error.code !== "string" || typeof error.message !== "string" || error.message.length > 4096 ||
      !(error.row === null || isUint(error.row)) || !(error.byteOffset === null || isUint(error.byteOffset))
    )) invalid();
  }
  return raw as ToolTask[];
}
