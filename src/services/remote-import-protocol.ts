import { isRecord, isUint } from "./result-values";

export interface RemoteImportPreview {
  id: string;
  name: string;
  columns: string[];
  rows: number;
}

export function decodeRemoteImportPreview(value: unknown): RemoteImportPreview | null {
  if (value === null) return null;
  if (!isRecord(value) || typeof value.id !== "string" ||
    !/^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/.test(value.id) ||
    typeof value.name !== "string" || value.name.length > 8192 ||
    !isUint(value.rows) || value.rows < 1 || value.rows > 64 ||
    !Array.isArray(value.columns) || value.columns.length < 1 || value.columns.length > 256 ||
    !value.columns.every(column => typeof column === "string" && column.length >= 1 && column.length <= 1024)) {
    throw new Error("Invalid remote import preview");
  }
  return { id: value.id, name: value.name, columns: value.columns, rows: value.rows };
}

export function decodeRemoteImportCount(value: unknown): number {
  if (!isUint(value) || value < 1 || value > 64) throw new Error("Invalid remote import row count");
  return value;
}
