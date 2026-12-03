import { decodeResultInfo, decodeResultPage } from "./browse-protocol";
import { decodeQueryId, decodeQueryJob } from "./query-protocol";
import { decodeEditResult } from "./edit-protocol";

import { invoke } from "@tauri-apps/api/core";

import {
    IPC_PROTOCOL_VERSION,
    type AppInfo,
    type SqliteConnectionInfo,
    type SqliteSchemaSnapshot,
    type SqliteSchemaIdentity,
    type SqliteTableDependencyImpact,
    type SqliteSchemaObject,
    type SqliteSchemaColumn,
    type SqliteSchemaObjectKind,
    type SqliteSchemaForeignKey,
    type SqliteSchemaIndexTerm,
    type SqliteSchemaIndex,
    type SqliteSchemaTableOptions,
    type IpcCommandArgs,
    type IpcCommandName,
    type IpcCommandResult,
} from "./ipc-contract";

export type BackendErrorCode =
    | "INVALID_ARGUMENT"
    | "PROTOCOL_MISMATCH"
    | "INTERNAL"
    | "DATABASE_OPEN_FAILED"
    | "DATABASE_CLOSE_FAILED"
    | "CONNECTION_NOT_FOUND"
    | "CONNECTION_LIMIT_REACHED"
    | "SCHEMA_READ_FAILED"
    | "SCHEMA_TOO_LARGE"
    | "QUERY_FAILED"
    | "CONNECTION_BUSY"
    | "RESULT_EXPIRED"
    | "RESULT_CANCELLED"
    | "RESULT_TIMED_OUT"
    | "EDIT_READ_ONLY"
    | "EDIT_TRANSACTION_OPEN"
    | "EDIT_SCHEMA_CHANGED"
    | "EDIT_ROW_MISSING"
    | "EDIT_ROW_CHANGED"
    | "EDIT_AFFECTED_ROWS"
    | "EDIT_CONSTRAINT"
    | "EDIT_BUSY"
    | "EDIT_UNKNOWN"
    | "EXPORT_FAILED";

export type IpcErrorCode =
    | BackendErrorCode
    | "TRANSPORT_ERROR"
    | "INVALID_RESPONSE";

const BACKEND_ERROR_CODES: ReadonlySet<string> = new Set([
    "INVALID_ARGUMENT",
    "PROTOCOL_MISMATCH",
    "INTERNAL",
    "DATABASE_OPEN_FAILED",
    "DATABASE_CLOSE_FAILED",
    "CONNECTION_NOT_FOUND",
    "CONNECTION_LIMIT_REACHED",
    "SCHEMA_READ_FAILED",
    "SCHEMA_TOO_LARGE",
    "QUERY_FAILED",
    "CONNECTION_BUSY",
    "RESULT_EXPIRED",
    "RESULT_CANCELLED",
    "RESULT_TIMED_OUT",
    "EDIT_READ_ONLY",
    "EDIT_TRANSACTION_OPEN",
    "EDIT_SCHEMA_CHANGED",
    "EDIT_ROW_MISSING",
    "EDIT_ROW_CHANGED",
    "EDIT_AFFECTED_ROWS",
    "EDIT_CONSTRAINT",
    "EDIT_BUSY",
    "EDIT_UNKNOWN",
    "EXPORT_FAILED",
]);

export class IpcError extends Error {
    readonly code: IpcErrorCode;

    constructor(
        code: IpcErrorCode,
        message: string,
        options?: ErrorOptions,
    ) {
        super(message, options);
        this.name = "IpcError";
        this.code = code;
    }
}

function isRecord(
    value: unknown,
): value is Record<string, unknown> {
    return (
        typeof value === "object" &&
        value !== null &&
        !Array.isArray(value)
    );
}

function isBackendError(
    value: unknown,
): value is {
    code: BackendErrorCode;
    message: string;
} {
    return (
        isRecord(value) &&
        typeof value.code === "string" &&
        BACKEND_ERROR_CODES.has(value.code) &&
        typeof value.message === "string"
    );
}

export function normalizeIpcError(error: unknown): IpcError {
    if (error instanceof IpcError) {
        return error;
    }

    if (isBackendError(error)) {
        return new IpcError(error.code, error.message, {
            cause: error,
        });
    }

    return new IpcError(
        "TRANSPORT_ERROR",
        "Cannot communicate with Rust backend",
        { cause: error },
    );
}

// Decode an untrusted Rust response.
function decodeAppInfo(response: unknown): AppInfo {
    if (
        !isRecord(response) ||
        typeof response.appName !== "string" ||
        typeof response.version !== "string" ||
        typeof response.protocolVersion !== "number" ||
        !Number.isInteger(response.protocolVersion)
    ) {
        throw new IpcError(
            "INVALID_RESPONSE",
            "Invalid get_app_info IPC response",
        );
    }

    if (response.protocolVersion !== IPC_PROTOCOL_VERSION) {
        throw new IpcError(
            "PROTOCOL_MISMATCH",
            "Unsupported IPC protocol version",
        );
    }

    return {
        appName: response.appName,
        version: response.version,
        protocolVersion: response.protocolVersion,
    };
}

function decodeSqliteConnectionInfo(response: unknown): SqliteConnectionInfo {
    if (
        !isRecord(response) ||
        typeof response.id !== "string" ||
        !/^sqlite-[1-9]\d*$/.test(response.id) ||
        typeof response.path !== "string" ||
        response.path.length === 0 ||
        typeof response.readOnly !== "boolean"
    ) {
        throw new IpcError(
            "INVALID_RESPONSE",
            "Invalid SQLite connection IPC response",
        );
    }

    return {
        id: response.id,
        path: response.path,
        readOnly: response.readOnly,
    };
}

function decodeSqliteConnectionList(response: unknown): readonly SqliteConnectionInfo[] {
    if (!Array.isArray(response) || response.length > 32) {
        throw new IpcError(
            "INVALID_RESPONSE",
            "Invalid SQLite connection list IPC response",
        );
    }

    const entries: SqliteConnectionInfo[] = response.map(decodeSqliteConnectionInfo);
    if (new Set(entries.map((entry) => entry.id)).size !== entries.length) {
        throw new IpcError(
            "INVALID_RESPONSE",
            "Duplicate SQLite connection identifiers",
        );
    }
    return entries;
}

const SCHEMA_OBJECT_KINDS = new Set<SqliteSchemaObjectKind>([
    "table", "view", "index", "trigger",
]);
const MAX_SCHEMA_OBJECTS = 2048;
const MAX_SCHEMA_COLUMNS = 16384;
const MAX_COLUMNS_PER_OBJECT = 2048;
const MAX_METADATA_TEXT_BYTES = 65536;
const MAX_SCHEMA_TEXT_BYTES = 4 * 1024 * 1024;

function isMetadataText(value: unknown): value is string {
    return typeof value === "string" &&
        utf8ByteLength(value) <= MAX_METADATA_TEXT_BYTES;
}

function utf8ByteLength(value: string): number {
    let bytes = 0;
    for (const symbol of value) {
        const codePoint = symbol.codePointAt(0)!;
        bytes += codePoint <= 0x7f ? 1 : codePoint <= 0x7ff ? 2 : codePoint <= 0xffff ? 3 : 4;
    }
    return bytes;
}

function isNonNegativeSafeInt(value: unknown): value is number {
    return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function decodeSchemaColumn(raw: unknown): SqliteSchemaColumn {
    if (!isRecord(raw) ||
        !isNonNegativeSafeInt(raw.cid) ||
        !isMetadataText(raw.name) ||
        !isMetadataText(raw.declaredType) ||
        typeof raw.notNull !== "boolean" ||
        !(raw.defaultSql === null || isMetadataText(raw.defaultSql)) ||
        !isNonNegativeSafeInt(raw.primaryKeyPosition) ||
        !isNonNegativeSafeInt(raw.hidden) || raw.hidden > 3) {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite schema column");
    }
    return {
        cid: raw.cid,
        name: raw.name,
        declaredType: raw.declaredType,
        notNull: raw.notNull,
        defaultSql: raw.defaultSql,
        primaryKeyPosition: raw.primaryKeyPosition,
        hidden: raw.hidden,
    };
}

const MAX_SCHEMA_RELATION_ENTRIES = 16384;

function isNullableMetadataText(value: unknown): value is string | null {
    return value === null || isMetadataText(value);
}

function decodeForeignKey(raw: unknown): SqliteSchemaForeignKey {
    if (!isRecord(raw) || !isNonNegativeSafeInt(raw.id) ||
        !isNonNegativeSafeInt(raw.sequence) || !isMetadataText(raw.referencedTable) ||
        !isMetadataText(raw.fromColumn) || !isNullableMetadataText(raw.toColumn) ||
        !isMetadataText(raw.onUpdate) || !isMetadataText(raw.onDelete) ||
        !isMetadataText(raw.matchName)) {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite foreign key");
    }
    return {
        id: raw.id, sequence: raw.sequence, referencedTable: raw.referencedTable,
        fromColumn: raw.fromColumn, toColumn: raw.toColumn, onUpdate: raw.onUpdate,
        onDelete: raw.onDelete, matchName: raw.matchName,
    };
}

function decodeIndexTerm(raw: unknown): SqliteSchemaIndexTerm {
    if (!isRecord(raw) || !isNonNegativeSafeInt(raw.sequence) ||
        typeof raw.cid !== "number" || !Number.isSafeInteger(raw.cid) || raw.cid < -2 ||
        !isNullableMetadataText(raw.name) || typeof raw.descending !== "boolean" ||
        !isNullableMetadataText(raw.collation) || typeof raw.key !== "boolean") {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite index term");
    }
    return {
        sequence: raw.sequence, cid: raw.cid, name: raw.name,
        descending: raw.descending, collation: raw.collation, key: raw.key,
    };
}

function decodeIndex(raw: unknown): SqliteSchemaIndex {
    if (!isRecord(raw) || !isMetadataText(raw.name) ||
        typeof raw.unique !== "boolean" || !isMetadataText(raw.origin) ||
        typeof raw.partial !== "boolean" || !Array.isArray(raw.terms) ||
        raw.terms.length > MAX_SCHEMA_RELATION_ENTRIES) {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite index metadata");
    }
    return { name: raw.name, unique: raw.unique, origin: raw.origin,
        partial: raw.partial, terms: raw.terms.map(decodeIndexTerm) };
}

function decodeTableOptions(raw: unknown): SqliteSchemaTableOptions | null {
    if (raw === null) return null;
    if (!isRecord(raw) || !isMetadataText(raw.tableType) ||
        typeof raw.withoutRowid !== "boolean" || typeof raw.strict !== "boolean") {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite table options");
    }
    return { tableType: raw.tableType, withoutRowid: raw.withoutRowid, strict: raw.strict };
}

function decodeSchemaDetails(raw: Record<string, unknown>): Partial<SqliteSchemaObject> {
    if (raw.rawDdl === undefined && raw.ddlRequiresReview === undefined &&
        raw.tableOptions === undefined && raw.foreignKeys === undefined && raw.indexes === undefined) {
        return {};
    }
    if (!isNullableMetadataText(raw.rawDdl) || typeof raw.ddlRequiresReview !== "boolean" ||
        (raw.rawDdl !== null && !raw.ddlRequiresReview) ||
        !Array.isArray(raw.foreignKeys) || raw.foreignKeys.length > MAX_SCHEMA_RELATION_ENTRIES ||
        !Array.isArray(raw.indexes) || raw.indexes.length > MAX_SCHEMA_RELATION_ENTRIES) {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite schema details");
    }
    const tableOptions = decodeTableOptions(raw.tableOptions);
    if ((raw.kind === "table") !== (tableOptions !== null) ||
        (raw.kind !== "table" && (raw.foreignKeys.length !== 0 || raw.indexes.length !== 0))) {
        throw new IpcError("INVALID_RESPONSE", "Unexpected SQLite table metadata");
    }
    return {
        rawDdl: raw.rawDdl, ddlRequiresReview: raw.ddlRequiresReview, tableOptions,
        foreignKeys: raw.foreignKeys.map(decodeForeignKey),
        indexes: raw.indexes.map(decodeIndex),
    };
}

function decodeSchemaObject(raw: unknown): SqliteSchemaObject {
    if (!isRecord(raw) ||
        !SCHEMA_OBJECT_KINDS.has(raw.kind as SqliteSchemaObjectKind) ||
        !isMetadataText(raw.name) ||
        !isMetadataText(raw.tableName) ||
        !Array.isArray(raw.columns) ||
        raw.columns.length > MAX_COLUMNS_PER_OBJECT) {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite schema object");
    }
    const columns = raw.columns.map(decodeSchemaColumn);
    if ((raw.kind === "index" || raw.kind === "trigger") && columns.length !== 0) {
        throw new IpcError("INVALID_RESPONSE", "Unexpected columns on SQLite schema object");
    }
    return {
        kind: raw.kind as SqliteSchemaObjectKind,
        name: raw.name,
        tableName: raw.tableName,
        columns,
        ...decodeSchemaDetails(raw),
    };
}

function decodeSchemaSnapshot(raw: unknown): SqliteSchemaSnapshot {
    if (!isRecord(raw) || raw.schema !== "main" ||
        !Array.isArray(raw.objects) || raw.objects.length > MAX_SCHEMA_OBJECTS) {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite schema snapshot");
    }
    let columnCount = 0;
    let textBytes = 0;
    let relationCount = 0;
    const objects: SqliteSchemaObject[] = [];
    for (const entry of raw.objects) {
        const object = decodeSchemaObject(entry);
        columnCount += object.columns.length;
        textBytes += utf8ByteLength(object.name) + utf8ByteLength(object.tableName);
        for (const column of object.columns) {
            textBytes += utf8ByteLength(column.name) + utf8ByteLength(column.declaredType);
            if (column.defaultSql !== null) textBytes += utf8ByteLength(column.defaultSql);
        }
        if (object.rawDdl != null) textBytes += utf8ByteLength(object.rawDdl);
        if (object.tableOptions) textBytes += utf8ByteLength(object.tableOptions.tableType);
        for (const fk of object.foreignKeys ?? []) {
            relationCount += 1;
            for (const value of [fk.referencedTable, fk.fromColumn, fk.toColumn,
                fk.onUpdate, fk.onDelete, fk.matchName]) {
                if (value !== null) textBytes += utf8ByteLength(value);
            }
        }
        for (const index of object.indexes ?? []) {
            relationCount += 1 + index.terms.length;
            textBytes += utf8ByteLength(index.name) + utf8ByteLength(index.origin);
            for (const term of index.terms) {
                if (term.name !== null) textBytes += utf8ByteLength(term.name);
                if (term.collation !== null) textBytes += utf8ByteLength(term.collation);
            }
        }
        if (columnCount > MAX_SCHEMA_COLUMNS || textBytes > MAX_SCHEMA_TEXT_BYTES ||
            relationCount > MAX_SCHEMA_RELATION_ENTRIES) {
            throw new IpcError("INVALID_RESPONSE", "SQLite schema response exceeds limits");
        }
        objects.push(object);
    }
    if (raw.schemaVersion !== undefined) {
        // SQLite schema_version is a signed 32-bit cookie, not a monotonic counter.
        if (typeof raw.schemaVersion !== "number" || !Number.isSafeInteger(raw.schemaVersion) ||
            raw.schemaVersion < -2147483648 || raw.schemaVersion > 2147483647) {
            throw new IpcError("INVALID_RESPONSE", "Invalid SQLite schema version");
        }
        return { schema: "main", objects, schemaVersion: raw.schemaVersion };
    }
    return { schema: "main", objects };
}

function decodeTableDependencyImpact(raw: unknown): SqliteTableDependencyImpact {
    const invalid = () => new IpcError("INVALID_RESPONSE", "Invalid SQLite table dependency report");
    const identity = (value: unknown, kinds: readonly SqliteSchemaObjectKind[]): SqliteSchemaIdentity => {
        if (!isRecord(value) || value.schema !== "main" ||
            !kinds.includes(value.kind as SqliteSchemaObjectKind) ||
            !isMetadataText(value.name) || value.name.length === 0) throw invalid();
        return { schema: "main", kind: value.kind as SqliteSchemaObjectKind, name: value.name };
    };
    if (!isRecord(raw) || typeof raw.schemaVersion !== "number" ||
        !Number.isInteger(raw.schemaVersion) || raw.schemaVersion < -2147483648 ||
        raw.schemaVersion > 2147483647 || typeof raw.dependenciesComplete !== "boolean") throw invalid();
    const table = identity(raw.table, ["table"]);
    let count = 1;
    let bytes = utf8ByteLength(table.name);
    const list = (value: unknown, kinds: readonly SqliteSchemaObjectKind[]) => {
        if (!Array.isArray(value) || value.length > MAX_SCHEMA_OBJECTS) throw invalid();
        const entries = value.map(entry => identity(entry, kinds));
        count += entries.length;
        for (const entry of entries) bytes += utf8ByteLength(entry.name);
        if (count > MAX_SCHEMA_OBJECTS + 1 || bytes > MAX_SCHEMA_TEXT_BYTES + MAX_METADATA_TEXT_BYTES ||
            new Set(entries.map(entry => JSON.stringify([entry.kind, entry.name]))).size !== entries.length) throw invalid();
        return entries;
    };
    const owned = list(raw.owned, ["index", "trigger"]);
    const referencingTables = list(raw.referencingTables, ["table"]);
    const unresolvedSqlObjects = list(raw.unresolvedSqlObjects, ["view", "trigger"]);
    if (raw.dependenciesComplete && (unresolvedSqlObjects.length || owned.some(entry => entry.kind === "trigger"))) throw invalid();
    return { schemaVersion: raw.schemaVersion, table, owned, referencingTables, unresolvedSqlObjects,
        dependenciesComplete: raw.dependenciesComplete };
}

// Rust's unit type is serialized as null by Tauri.
// Undefined is also accepted for mocked transports.
function decodeVoid(response: unknown): void {
    if (response !== null && response !== undefined) {
        throw new IpcError(
            "INVALID_RESPONSE",
            "Invalid check_ipc_protocol IPC response",
        );
    }
}

// Every registered frontend command must have a decoder.
const RESPONSE_DECODERS: {
    [C in IpcCommandName]: (
        value: unknown,
    ) => IpcCommandResult<C>;
} = {
    start_sqlite_query: (value) => decodeQueryResponse(() => decodeQueryId(value)),
    poll_sqlite_query: (value) => decodeQueryResponse(() => decodeQueryJob(value)),
    cancel_sqlite_query: decodeVoid,
    open_sqlite_table_result: (value) => decodeQueryResponse(() => decodeResultInfo(value)),
    get_sqlite_result_page: (value) => decodeQueryResponse(() => decodeResultPage(value)),
    close_sqlite_result: decodeVoid,
    commit_sqlite_edit: (value) => decodeQueryResponse(() => decodeEditResult(value)),
    cancel_sqlite_edit: decodeVoid,
    export_sqlite_selection: (value) => {
        if (typeof value !== "boolean") throw new IpcError("INVALID_RESPONSE", "Invalid selection export response");
        return value;
    },
    get_app_info: decodeAppInfo,
    check_ipc_protocol: decodeVoid,
    open_sqlite_connection: decodeSqliteConnectionInfo,
    list_sqlite_connections: decodeSqliteConnectionList,
    close_sqlite_connection: decodeVoid,
    get_sqlite_schema: decodeSchemaSnapshot,
    get_sqlite_table_dependencies: decodeTableDependencyImpact,
};

export async function invokeIpc<C extends IpcCommandName>(
    command: C,
    ...args: IpcCommandArgs<C> extends undefined
        ? []
        : [args: IpcCommandArgs<C>]
): Promise<IpcCommandResult<C>> {
    try {
        const response: unknown =
            args.length === 0
                ? await invoke<unknown>(command)
                : await invoke<unknown>(
                    command,
                    args[0] as Record<string, unknown>,
                );

        return RESPONSE_DECODERS[command](response);
    } catch (error: unknown) {
        throw normalizeIpcError(error);
    }
}

function decodeQueryResponse<T>(decode: () => T): T {
    try { return decode(); } catch {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQL execution response");
    }
}
