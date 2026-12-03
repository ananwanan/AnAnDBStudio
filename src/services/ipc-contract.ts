import type { Channel } from "@tauri-apps/api/core";
import type { FileKind, ToolFile, ToolTask } from "./tool-protocol";
import type { SchemaSyncPreview } from "./schema-sync";
import type { MySqlMutationCommands } from "./mysql-mutation-protocol";
import type { ResultInfo, ResultPage, TableRequest } from "./browse-protocol";
import type { QueryJob } from "./query-protocol";
import type { EditResult } from "./edit-protocol";
import type { SelectedSshFile, SshFileKind } from "./ssh-connections";

import type { PostgresCommands } from "./postgres-mutation-protocol";
import type { RemoteCommands } from "./remote-protocol";


export const IPC_PROTOCOL_VERSION = 1;

export interface AppInfo {
    readonly appName: string;
    readonly version: string;
    readonly protocolVersion: number;
}

export interface SqliteConnectionInfo {
    readonly id: string;
    readonly path: string;
    readonly readOnly: boolean;
}

export type SqliteSchemaObjectKind = "table" | "view" | "index" | "trigger";

export interface SqliteSchemaColumn {
    readonly cid: number;
    readonly name: string;
    readonly declaredType: string;
    readonly notNull: boolean;
    readonly defaultSql: string | null;
    readonly primaryKeyPosition: number;
    readonly hidden: number;
    readonly collation?: string | null;
    readonly autoIncrement?: boolean | null;
}

export interface SqliteSchemaObject {
    readonly kind: SqliteSchemaObjectKind;
    readonly name: string;
    readonly tableName: string;
    readonly ddl?: string | null;
    readonly requiresOriginalDdl?: boolean;
    readonly tableOptions?: {
        readonly tableType: string;
        readonly strict: boolean;
        readonly withoutRowid: boolean;
    } | null;
    readonly foreignKeys?: readonly {
        readonly id: number;
        readonly position: number;
        readonly targetTable: string;
        readonly sourceColumn: string;
        readonly targetColumn: string | null;
        readonly onUpdate: string;
        readonly onDelete: string;
        readonly matchType: string;
    }[];
    readonly index?: {
        readonly unique: boolean;
        readonly origin: string;
        readonly partial: boolean;
        readonly terms: readonly {
            readonly cid: number;
            readonly column: string | null;
            readonly descending: boolean;
            readonly collation: string | null;
            readonly key: boolean;
        }[];
    } | null;
    readonly columns: readonly SqliteSchemaColumn[];
}

export interface SqliteSchemaSnapshot {
    readonly schema: "main";
    readonly schemaVersion?: number;
    readonly objects: readonly SqliteSchemaObject[];
}

export type SqliteColumnType = "integer" | "real" | "text" | "blob" | "any" | "numeric";

export type SqliteColumnDefault =
    | { kind: "null" | "currentTimestamp" }
    | { kind: "integer" | "real" | "text" | "expression"; value: string };

export interface SqliteColumnDefinition {
    name: string;
    columnType: SqliteColumnType;
    notNull: boolean;
    unique: boolean;
    default?: SqliteColumnDefault;
    collation?: "binary" | "nocase" | "rtrim";
    generated?: { expression: string; stored: boolean };
    check?: string;
}

export type SqliteReferentialAction = "noAction" | "restrict" | "cascade" | "setNull" | "setDefault";

export interface SqliteForeignKeyDraft {
    columns: number[];
    targetTable: string;
    targetColumns: string[];
    onUpdate: SqliteReferentialAction;
    onDelete: SqliteReferentialAction;
    deferred: boolean;
}

export interface SqliteTableDraft {
    name: string;
    columns: SqliteColumnDefinition[];
    primaryKey: number[];
    autoIncrement: boolean;
    strict: boolean;
    withoutRowid: boolean;
    checks?: string[];
    foreignKeys?: SqliteForeignKeyDraft[];
}

export interface SqliteCreateTablePlan {
    sql: string;
    affectedObject: string;
}

export interface SqliteIndexDraft {
    table: string;
    terms: ({ column: string; descending: boolean } | { expression: string; descending: boolean })[];
    unique: boolean;
    predicate?: string;
}

export type SchemaChange =
    | { kind: "renameTable"; table: string; name: string }
    | { kind: "renameColumn"; table: string; column: string; name: string }
    | { kind: "addColumn"; table: string; column: SqliteColumnDefinition }
    | { kind: "replaceTableDefinition"; table: string; ddl: string }
    | { kind: "reorderColumns"; table: string; columns: string[] }
    | { kind: "changeColumnType"; table: string; column: string; columnType: SqliteColumnType }
    | { kind: "dropColumn"; table: string; column: string }
    | { kind: "dropObject"; objectKind: SqliteSchemaObjectKind; name: string }
    | ({ kind: "defineIndex"; name: string; replace: boolean } & SqliteIndexDraft)
    | { kind: "defineObject"; objectKind: Exclude<SqliteSchemaObjectKind, "table">; name: string; ddl: string; replace: boolean };

export interface SchemaChangePlan {
    schemaVersion: number;
    sql: readonly string[];
    affectedObjects: readonly string[];
    warnings: readonly string[];
    destructive: boolean;
    requiresBackup: boolean;
    definitionBefore: string | null;
    definitionAfter: string | null;
}

export type WorkbenchFileFormat = "sql" | "svg" | "png";

export type SchemaMigrationProgress =
    | { stage: "backup" | "applying"; completed: number; total: number }
    | { stage: "verifying" };

interface CommitSchemaChangeArgs {
    id: string;
    operationId: string;
    payload: string;
    expectedVersion: number;
    progress: Channel<SchemaMigrationProgress>;
}

export interface UpdateStatus {
    enabled: boolean;
    channel: "stable";
}

export interface AvailableUpdate {
    version: string;
    notes: string | null;
}

export interface UpdateProgress {
    downloaded: number;
    total: number | null;
}

export interface IpcCommands extends RemoteCommands, MySqlMutationCommands, PostgresCommands {
    plan_sqlite_schema_change: { args: { id: string; payload: string }; result: SchemaChangePlan };
    commit_sqlite_schema_change: { args: CommitSchemaChangeArgs; result: SchemaChangePlan };
    pick_sqlite_tool_file: { args: { mode: "input" | "output"; kind: FileKind }; result: ToolFile | null };
    start_sqlite_tool: { args: { id: string; payload: string; confirmed: boolean; timeoutMs: number }; result: string };
    list_sqlite_tools: { args: undefined; result: ToolTask[] };
    cancel_sqlite_tool: { args: { jobId: string }; result: void };
    preview_sqlite_schema_sync: { args: { sourceId: string; targetId: string; includeIndexRemovals: boolean }; result: SchemaSyncPreview };
    save_workbench_file: { args: { format: WorkbenchFileFormat; data: string }; result: boolean };
    open_sql_document: { args: undefined; result: string | null };
    choose_ssh_file: { args: { kind: SshFileKind }; result: SelectedSshFile | null };
    get_app_update_status: { args: undefined; result: UpdateStatus };
    check_app_update: { args: undefined; result: AvailableUpdate | null };
    download_app_update: { args: { version: string; progress: Channel<UpdateProgress> }; result: void };
    install_app_update: { args: { version: string }; result: void };
    plan_sqlite_create_table: { args: { payload: string }; result: SqliteCreateTablePlan };
    create_sqlite_table: { args: { id: string; payload: string; expectedVersion: number }; result: SqliteCreateTablePlan };
    start_sqlite_query: { args: { id: string; sql: string; timeoutMs: number; capture?: boolean }; result: string };
    poll_sqlite_query: { args: { id: string; jobId: string }; result: QueryJob };
    open_sqlite_table_result: { args: { id: string; request: TableRequest; timeoutMs: number; countRows?: boolean }; result: ResultInfo };
    get_sqlite_result_page: { args: { id: string; sessionId: string; offset: number; limit: number; timeoutMs: number }; result: ResultPage };
    close_sqlite_result: { args: { id: string; sessionId: string }; result: void };
    commit_sqlite_edit: { args: { id: string; sessionId: string; operationId: string; payload: string; timeoutMs: number }; result: EditResult };
    cancel_sqlite_edit: { args: { id: string; operationId: string }; result: void };
    export_sqlite_selection: { args: { format: "csv" | "tsv"; data: string }; result: boolean };
    cancel_sqlite_query: { args: { id: string; jobId: string }; result: void };

    get_app_info: {
        args: undefined;
        result: AppInfo;
    };

    check_ipc_protocol: {
        args: {
            readonly protocolVersion: number;
        };
        result: void;
    };

    open_sqlite_connection: {
        args: {
            readonly path: string;
            readonly readOnly: boolean;
        };
        result: SqliteConnectionInfo;
    };

    list_sqlite_connections: {
        args: undefined;
        result: readonly SqliteConnectionInfo[];
    };

    close_sqlite_connection: {
        args: { readonly id: string };
        result: void;
    };

    get_sqlite_schema: {
        args: { readonly id: string };
        result: SqliteSchemaSnapshot;
    };
}

export type IpcCommandName = keyof IpcCommands;

export type IpcCommandArgs<C extends IpcCommandName> =
    IpcCommands[C]["args"];

export type IpcCommandResult<C extends IpcCommandName> =
    IpcCommands[C]["result"];
