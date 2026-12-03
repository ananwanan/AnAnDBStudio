import { decodeRemoteImportCount, decodeRemoteImportPreview } from "./remote-import-protocol";
import { decodeToolFile, decodeToolId, decodeTools } from "./tool-protocol";
import { decodeMySqlDdlPlan, decodeMySqlEditSummary } from "./mysql-mutation-protocol";
import { decodePostgresEditSummary, decodePostgresPlan } from "./postgres-mutation-protocol";
import {
    decodeRemoteConnection, decodeRemoteDefinition, decodeRemoteJob, decodeRemotePage,
    decodeRemoteSchema, decodeRemoteSchemaSyncPreview, decodeRemoteTablePage,
} from "./remote-protocol";
import { decodeSchemaSyncPreview } from "./schema-sync";
import { decodeResultInfo, decodeResultPage } from "./browse-protocol";
import { decodeQueryId, decodeQueryJob } from "./query-protocol";
import { decodeEditResult } from "./edit-protocol";

import { invoke } from "@tauri-apps/api/core";

import {
    IPC_PROTOCOL_VERSION,
    type AppInfo,
    type UpdateStatus,
    type AvailableUpdate,
    type SqliteConnectionInfo,
    type SqliteSchemaSnapshot,
    type SqliteSchemaObject,
    type SqliteSchemaColumn,
    type SqliteSchemaObjectKind,
    type IpcCommandArgs,
    type IpcCommandName,
    type IpcCommandResult,
} from "./ipc-contract";

export type BackendErrorCode =
    | "UPDATE_FAILED"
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
    "UPDATE_FAILED",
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
function decodeUpdateStatus(response: unknown): UpdateStatus {
    if (!isRecord(response) || typeof response.enabled !== "boolean" || response.channel !== "stable") {
        throw new IpcError("INVALID_RESPONSE", "Invalid update status");
    }
    return { enabled: response.enabled, channel: response.channel };
}

function decodeAvailableUpdate(response: unknown): AvailableUpdate | null {
    if (response === null) return null;
    if (!isRecord(response) || typeof response.version !== "string" || response.version.length > 100 ||
        !(response.notes === null || (typeof response.notes === "string" && response.notes.length <= 256 * 1024))) {
        throw new IpcError("INVALID_RESPONSE", "Invalid update response");
    }
    return { version: response.version, notes: response.notes };
}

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

function decodeSchemaColumn(raw: unknown, budget: SchemaDetailBudget, versioned: boolean): SqliteSchemaColumn {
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
    const autoIncrement = raw.autoIncrement;
    if (versioned && autoIncrement !== null && typeof autoIncrement !== "boolean") {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite column autoincrement status");
    }
    return {
        cid: raw.cid,
        name: raw.name,
        declaredType: raw.declaredType,
        notNull: raw.notNull,
        defaultSql: raw.defaultSql,
        primaryKeyPosition: raw.primaryKeyPosition,
        hidden: raw.hidden,
        ...(versioned ? {
            collation: optionalSchemaDetailText(raw.collation, budget),
            autoIncrement: typeof autoIncrement === "boolean" ? autoIncrement : null,
        } : {}),
    };
}

type SchemaDetailBudget = { count: number; textBytes: number };

function readSchemaDetailText(value: unknown, budget: SchemaDetailBudget): string {
    if (!isMetadataText(value)) throw new IpcError("INVALID_RESPONSE", "Invalid SQLite schema detail");
    budget.textBytes += utf8ByteLength(value);
    return value;
}

function optionalSchemaDetailText(value: unknown, budget: SchemaDetailBudget): string | null {
    return value === null ? null : readSchemaDetailText(value, budget);
}

function schemaDetailRows(value: unknown, budget: SchemaDetailBudget): unknown[] {
    if (!Array.isArray(value) || budget.count + value.length > 16384) {
        throw new IpcError("INVALID_RESPONSE", "SQLite schema response exceeds detail limit");
    }
    budget.count += value.length;
    return value;
}

function decodeSchemaDetails(raw: Record<string, unknown>, budget: SchemaDetailBudget) {
    if (typeof raw.requiresOriginalDdl !== "boolean") {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite schema DDL status");
    }
    const ddl = optionalSchemaDetailText(raw.ddl, budget);
    if (raw.requiresOriginalDdl !== (ddl !== null)) {
        throw new IpcError("INVALID_RESPONSE", "Inconsistent SQLite schema DDL status");
    }
    const options = raw.tableOptions;
    const metadata = raw.index;
    if (!(options === null || (isRecord(options) &&
        typeof options.strict === "boolean" && typeof options.withoutRowid === "boolean")) ||
        !(metadata === null || (isRecord(metadata) &&
            typeof metadata.unique === "boolean" && typeof metadata.partial === "boolean"))) {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite table or index metadata");
    }
    if ((options !== null) !== (raw.kind === "table") ||
        (metadata !== null) !== (raw.kind === "index")) {
        throw new IpcError("INVALID_RESPONSE", "Unexpected SQLite table or index metadata");
    }
    const tableOptions = options === null ? null : {
        tableType: readSchemaDetailText(options.tableType, budget),
        strict: options.strict === true,
        withoutRowid: options.withoutRowid === true,
    };
    const foreignKeys = schemaDetailRows(raw.foreignKeys, budget).map(key => {
        if (!isRecord(key) || !isNonNegativeSafeInt(key.id) || !isNonNegativeSafeInt(key.position)) {
            throw new IpcError("INVALID_RESPONSE", "Invalid SQLite foreign key metadata");
        }
        return {
            id: key.id,
            position: key.position,
            targetTable: readSchemaDetailText(key.targetTable, budget),
            sourceColumn: readSchemaDetailText(key.sourceColumn, budget),
            targetColumn: optionalSchemaDetailText(key.targetColumn, budget),
            onUpdate: readSchemaDetailText(key.onUpdate, budget),
            onDelete: readSchemaDetailText(key.onDelete, budget),
            matchType: readSchemaDetailText(key.matchType, budget),
        };
    });
    const index = metadata === null ? null : {
        unique: metadata.unique === true,
        partial: metadata.partial === true,
        origin: readSchemaDetailText(metadata.origin, budget),
        terms: schemaDetailRows(metadata.terms, budget).map(term => {
            if (!isRecord(term) || !(isNonNegativeSafeInt(term.cid) || term.cid === -1 || term.cid === -2) ||
                typeof term.descending !== "boolean" || typeof term.key !== "boolean") {
                throw new IpcError("INVALID_RESPONSE", "Invalid SQLite index term");
            }
            return {
                cid: term.cid,
                column: optionalSchemaDetailText(term.column, budget),
                collation: optionalSchemaDetailText(term.collation, budget),
                descending: term.descending,
                key: term.key,
            };
        }),
    };
    return { ddl, requiresOriginalDdl: raw.requiresOriginalDdl, tableOptions, index, foreignKeys };
}

function decodeSchemaObject(raw: unknown, budget: SchemaDetailBudget, versioned: boolean): SqliteSchemaObject {
    if (!isRecord(raw) ||
        !SCHEMA_OBJECT_KINDS.has(raw.kind as SqliteSchemaObjectKind) ||
        !isMetadataText(raw.name) ||
        !isMetadataText(raw.tableName) ||
        !Array.isArray(raw.columns) ||
        raw.columns.length > MAX_COLUMNS_PER_OBJECT) {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite schema object");
    }
    const columns = raw.columns.map(column => decodeSchemaColumn(column, budget, versioned));
    if ((raw.kind === "index" || raw.kind === "trigger") && columns.length !== 0) {
        throw new IpcError("INVALID_RESPONSE", "Unexpected columns on SQLite schema object");
    }
    return {
        kind: raw.kind as SqliteSchemaObjectKind,
        name: raw.name,
        tableName: raw.tableName,
        columns,
        ...(versioned ? decodeSchemaDetails(raw, budget) : {}),
    };
}

function decodeSchemaSnapshot(raw: unknown): SqliteSchemaSnapshot {
    if (!isRecord(raw) || raw.schema !== "main" ||
        !Array.isArray(raw.objects) || raw.objects.length > MAX_SCHEMA_OBJECTS) {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite schema snapshot");
    }
    let columnCount = 0;
    const schemaVersion = raw.schemaVersion;
    if (schemaVersion !== undefined &&
        (typeof schemaVersion !== "number" || !Number.isInteger(schemaVersion) ||
            schemaVersion < -2147483648 || schemaVersion > 2147483647)) {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite schema version");
    }
    const budget: SchemaDetailBudget = { count: 0, textBytes: 0 };
    const objects: SqliteSchemaObject[] = [];
    for (const entry of raw.objects) {
        const object = decodeSchemaObject(entry, budget, schemaVersion !== undefined);
        columnCount += object.columns.length;
        budget.textBytes += utf8ByteLength(object.name) + utf8ByteLength(object.tableName);
        for (const column of object.columns) {
            budget.textBytes += utf8ByteLength(column.name) + utf8ByteLength(column.declaredType);
            if (column.defaultSql !== null) budget.textBytes += utf8ByteLength(column.defaultSql);
        }
        if (columnCount > MAX_SCHEMA_COLUMNS || budget.textBytes > MAX_SCHEMA_TEXT_BYTES) {
            throw new IpcError("INVALID_RESPONSE", "SQLite schema response exceeds limits");
        }
        objects.push(object);
    }
    return { schema: "main", objects, ...(schemaVersion === undefined ? {} : { schemaVersion }) };
}

function decodeCreateTablePlan(raw: unknown) {
    if (!isRecord(raw) || !isMetadataText(raw.affectedObject) ||
        !isMetadataText(raw.sql)) {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite create table plan");
    }
    return { sql: raw.sql, affectedObject: raw.affectedObject };
}

function readPlanStrings(raw: unknown, limit: number): string[] {
    if (!Array.isArray(raw) || raw.length > limit || !raw.every(isMetadataText)) {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite migration plan details");
    }
    return raw;
}

function decodeSchemaChangePlan(raw: unknown) {
    if (!isRecord(raw) || typeof raw.schemaVersion !== "number" ||
        !Number.isInteger(raw.schemaVersion) || raw.schemaVersion < -2147483648 || raw.schemaVersion > 2147483647 ||
        typeof raw.destructive !== "boolean" || typeof raw.requiresBackup !== "boolean" ||
        !(raw.definitionBefore === null || isMetadataText(raw.definitionBefore)) ||
        !(raw.definitionAfter === null || isMetadataText(raw.definitionAfter))) {
        throw new IpcError("INVALID_RESPONSE", "Invalid SQLite migration plan");
    }
    return {
        schemaVersion: raw.schemaVersion,
        sql: readPlanStrings(raw.sql, MAX_SCHEMA_OBJECTS + 16),
        affectedObjects: readPlanStrings(raw.affectedObjects, MAX_SCHEMA_OBJECTS + 16),
        warnings: readPlanStrings(raw.warnings, 16),
        destructive: raw.destructive,
        requiresBackup: raw.requiresBackup,
        definitionBefore: raw.definitionBefore,
        definitionAfter: raw.definitionAfter,
    };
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
    preview_sqlite_schema_sync: (value) => {
        try { return decodeSchemaSyncPreview(value); } catch {
            throw new IpcError("INVALID_RESPONSE", "Invalid schema synchronization preview");
        }
    },
    save_workbench_file: (value) => {
        if (typeof value === "boolean") return value;
        throw new IpcError("INVALID_RESPONSE", "Invalid file save response");
    },
    open_sql_document: (value) => {
        if (value === null || (typeof value === "string" && utf8ByteLength(value) <= 256 * 1024)) return value;
        throw new IpcError("INVALID_RESPONSE", "Invalid SQL file response");
    },
    start_sqlite_query: (value) => decodeQueryResponse(() => decodeQueryId(value)),
    poll_sqlite_query: (value) => decodeQueryResponse(() => decodeQueryJob(value)),
    cancel_sqlite_query: decodeVoid,
    open_sqlite_table_result: (value) => decodeQueryResponse(() => decodeResultInfo(value)),
    get_sqlite_result_page: (value) => decodeQueryResponse(() => decodeResultPage(value)),
    close_sqlite_result: decodeVoid,
    commit_sqlite_edit: (value) => decodeQueryResponse(() => decodeEditResult(value)),
    cancel_sqlite_edit: decodeVoid,
    pick_sqlite_tool_file: (value) => decodeQueryResponse(() => decodeToolFile(value)),
    start_sqlite_tool: (value) => decodeQueryResponse(() => decodeToolId(value)),
    list_sqlite_tools: (value) => decodeQueryResponse(() => decodeTools(value)),
    cancel_sqlite_tool: decodeVoid,
    export_remote_result: (value) => {
        if (value !== null && (!isNonNegativeSafeInt(value) || value > 250000)) {
            throw new IpcError("INVALID_RESPONSE", "Invalid remote export result");
        }
        return value;
    },
    export_sqlite_selection: (value) => {
        if (typeof value !== "boolean") throw new IpcError("INVALID_RESPONSE", "Invalid selection export response");
        return value;
    },
    get_app_info: decodeAppInfo,
    get_app_update_status: decodeUpdateStatus,
    check_app_update: decodeAvailableUpdate,
    download_app_update: decodeVoid,
    install_app_update: decodeVoid,
    check_ipc_protocol: decodeVoid,
    open_sqlite_connection: decodeSqliteConnectionInfo,
    list_sqlite_connections: decodeSqliteConnectionList,
    close_sqlite_connection: decodeVoid,
    get_sqlite_schema: decodeSchemaSnapshot,
    plan_sqlite_create_table: decodeCreateTablePlan,
    choose_ssh_file: (raw) => {
        if (raw === null) return null;
        if (!isRecord(raw) || typeof raw.token !== "string" || !/^[a-f0-9-]{36}$/.test(raw.token) ||
            typeof raw.name !== "string" || raw.name.length === 0 || raw.name.length > 500) {
            throw new IpcError("INVALID_RESPONSE", "Invalid SSH file selection");
        }
        return { token: raw.token, name: raw.name };
    },
    create_sqlite_table: decodeCreateTablePlan,
    plan_sqlite_schema_change: decodeSchemaChangePlan,
    commit_sqlite_schema_change: decodeSchemaChangePlan,
    open_remote_connection: value => decodeQueryResponse(() => decodeRemoteConnection(value)),
    test_remote_connection: value => decodeQueryResponse(() => decodeRemoteConnection(value)),
    list_remote_connections: value => decodeQueryResponse(() => {
        if (!Array.isArray(value) || value.length > 8) throw new Error("Invalid remote connection list");
        return value.map(decodeRemoteConnection);
    }),
    close_remote_connection: decodeVoid,
    preview_remote_schema_sync: value => decodeQueryResponse(() => decodeRemoteSchemaSyncPreview(value)),
    get_remote_schema: value => decodeQueryResponse(() => decodeRemoteSchema(value)),
    get_remote_definition: value => decodeQueryResponse(() => decodeRemoteDefinition(value)),
    start_remote_query: value => decodeQueryResponse(() => decodeQueryId(value)),
    poll_remote_query: value => decodeQueryResponse(() => decodeRemoteJob(value)),
    cancel_remote_query: decodeVoid,
    get_remote_result_page: value => decodeQueryResponse(() => decodeRemotePage(value)),
    browse_remote_table: value => decodeQueryResponse(() => decodeRemoteTablePage(value)),
    preview_remote_jsonl: value => decodeQueryResponse(() => decodeRemoteImportPreview(value)),
    apply_remote_jsonl: value => decodeQueryResponse(() => decodeRemoteImportCount(value)),
    plan_mysql_ddl: value => decodeQueryResponse(() => decodeMySqlDdlPlan(value)),
    apply_mysql_ddl: value => decodeQueryResponse(() => decodeMySqlDdlPlan(value)),
    edit_mysql_table: value => decodeQueryResponse(() => decodeMySqlEditSummary(value)),
    plan_postgres_ddl: value => decodeQueryResponse(() => decodePostgresPlan(value)),
    apply_postgres_ddl: value => decodeQueryResponse(() => decodePostgresPlan(value)),
    edit_postgres_table: value => decodeQueryResponse(() => decodePostgresEditSummary(value)),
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
