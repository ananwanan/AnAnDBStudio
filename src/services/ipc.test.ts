
import { invoke } from "@tauri-apps/api/core";
import {
    beforeEach,
    describe,
    expect,
    it,
    vi,
} from "vitest";

import {
    IpcError,
    invokeIpc,
    normalizeIpcError,
} from "./ipc";

vi.mock("@tauri-apps/api/core", () => ({
    invoke: vi.fn(),
}));

const invokeMock = vi.mocked(invoke);

const validAppInfo = {
    appName: "AnAnDB Studio",
    version: "0.1.0",
    protocolVersion: 1,
};

beforeEach(() => {
    invokeMock.mockReset();
});

describe("typed IPC", () => {
    it("decodes table dependency reports and rejects false certainty", async () => {
        const report = {
            schemaVersion: 12,
            table: { schema: "main", kind: "table", name: "parent" },
            owned: [{ schema: "main", kind: "index", name: "ix" }],
            referencingTables: [{ schema: "main", kind: "table", name: "child" }],
            unresolvedSqlObjects: [{ schema: "main", kind: "view", name: "v" }],
            dependenciesComplete: false,
        };
        const args = { id: "sqlite-1", table: "parent" };
        invokeMock.mockResolvedValue(report);
        await expect(invokeIpc("get_sqlite_table_dependencies", args)).resolves.toEqual(report);
        expect(invokeMock).toHaveBeenCalledWith("get_sqlite_table_dependencies", args);
        invokeMock.mockResolvedValue({ ...report, dependenciesComplete: true });
        await expect(invokeIpc("get_sqlite_table_dependencies", args)).rejects.toMatchObject({ code: "INVALID_RESPONSE" });
        invokeMock.mockResolvedValue({ ...report, referencingTables: [{ schema: "temp", kind: "table", name: "child" }] });
        await expect(invokeIpc("get_sqlite_table_dependencies", args)).rejects.toMatchObject({ code: "INVALID_RESPONSE" });
        invokeMock.mockResolvedValue({ ...report, owned: [...report.owned, ...report.owned] });
        await expect(invokeIpc("get_sqlite_table_dependencies", args)).rejects.toMatchObject({ code: "INVALID_RESPONSE" });
    });

    it("preserves extended SQLite metadata including expression terms and raw DDL", async () => {
        const schema = {
            schema: "main", schemaVersion: 12,
            objects: [{
                kind: "table", name: "child", tableName: "child", columns: [],
                rawDdl: "CREATE TABLE child(a TEXT, b INTEGER REFERENCES parent(id))",
                ddlRequiresReview: true,
                tableOptions: { tableType: "table", withoutRowid: false, strict: false },
                foreignKeys: [{
                    id: 0, sequence: 0, referencedTable: "parent", fromColumn: "b",
                    toColumn: "id", onUpdate: "NO ACTION", onDelete: "CASCADE", matchName: "NONE",
                }],
                indexes: [{
                    name: "idx", unique: false, origin: "c", partial: true,
                    terms: [{ sequence: 0, cid: -2, name: null, descending: true, collation: "BINARY", key: true }],
                }],
            }],
        };
        invokeMock.mockResolvedValue(schema);
        await expect(invokeIpc("get_sqlite_schema", { id: "1" })).resolves.toEqual(schema);
        invokeMock.mockResolvedValue({ ...schema, schemaVersion: 2147483648 });
        await expect(invokeIpc("get_sqlite_schema", { id: "1" })).rejects.toMatchObject({ code: "INVALID_RESPONSE" });
        invokeMock.mockResolvedValue({ ...schema, objects: [{ ...schema.objects[0], ddlRequiresReview: false }] });
        await expect(invokeIpc("get_sqlite_schema", { id: "1" })).rejects.toMatchObject({ code: "INVALID_RESPONSE" });
    });

    it("accepts older SQLite schema response without inventing metadata", async () => {
        const schema = { schema: "main", objects: [{ kind: "table", name: "t", tableName: "t", columns: [] }] };
        invokeMock.mockResolvedValue(schema);
        await expect(invokeIpc("get_sqlite_schema", { id: "1" })).resolves.toEqual(schema);
    });

    it("decodes app info", async () => {
        invokeMock.mockResolvedValue(validAppInfo);

        await expect(
            invokeIpc("get_app_info"),
        ).resolves.toEqual(validAppInfo);

        expect(invokeMock).toHaveBeenCalledExactlyOnceWith(
            "get_app_info",
        );
    });

    it("passes typed command arguments", async () => {
        invokeMock.mockResolvedValue(null);

        await expect(
            invokeIpc("check_ipc_protocol", {
                protocolVersion: 1,
            }),
        ).resolves.toBeUndefined();

        expect(invokeMock).toHaveBeenCalledWith(
            "check_ipc_protocol",
            { protocolVersion: 1 },
        );
    });

    it("rejects invalid response shapes", async () => {
        invokeMock.mockResolvedValue({
            appName: "AnAnDB Studio",
            version: 123,
            protocolVersion: 1,
        });

        await expect(
            invokeIpc("get_app_info"),
        ).rejects.toMatchObject({
            code: "INVALID_RESPONSE",
        });
    });

    it("rejects unsupported versions", async () => {
        invokeMock.mockResolvedValue({
            ...validAppInfo,
            protocolVersion: 2,
        });

        await expect(
            invokeIpc("get_app_info"),
        ).rejects.toMatchObject({
            code: "PROTOCOL_MISMATCH",
        });
    });

    it("rejects unexpected unit responses", async () => {
        invokeMock.mockResolvedValue({ unexpected: true });

        await expect(
            invokeIpc("check_ipc_protocol", {
                protocolVersion: 1,
            }),
        ).rejects.toMatchObject({
            code: "INVALID_RESPONSE",
        });
    });

    it("preserves backend errors", async () => {
        invokeMock.mockRejectedValue({
            code: "INVALID_ARGUMENT",
            message: "Invalid request",
        });

        await expect(
            invokeIpc("get_app_info"),
        ).rejects.toMatchObject({
            code: "INVALID_ARGUMENT",
            message: "Invalid request",
        });
    });

    it("normalizes unknown failures", async () => {
        invokeMock.mockRejectedValue("Unexpected failure");

        await expect(
            invokeIpc("get_app_info"),
        ).rejects.toMatchObject({
            code: "TRANSPORT_ERROR",
        });
    });

    it("does not accept unknown backend codes", () => {
        const error = normalizeIpcError({
            code: "UNKNOWN_CODE",
            message: "Error",
        });

        expect(error.code).toBe("TRANSPORT_ERROR");
    });

    it("preserves existing IpcError instances", () => {
        const original = new IpcError(
            "INVALID_RESPONSE",
            "Bad response",
        );

        expect(normalizeIpcError(original)).toBe(original);
    });
});

// Compile-time contract assertions; this function is not executed.
function assertCommandTypes(): void {
    // @ts-expect-error Unknown command must be rejected.
    void invokeIpc("unknown_command");

    // @ts-expect-error This command requires arguments.
    void invokeIpc("check_ipc_protocol");

    // @ts-expect-error Parameterless command rejects arguments.
    void invokeIpc("get_app_info", { value: 1 });

    void invokeIpc("check_ipc_protocol", {
        // @ts-expect-error Protocol version must be a number.
        protocolVersion: "1",
    });
}

void assertCommandTypes;
