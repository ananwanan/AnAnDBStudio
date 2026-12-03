
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const root = new URL("../", import.meta.url);

function read(path) {
    return readFileSync(new URL(path, root), "utf8");
}

const commands = [
    "get_app_info",
    "get_app_update_status",
    "check_app_update",
    "download_app_update",
    "install_app_update",
    "check_ipc_protocol",
    "open_sqlite_connection",
    "list_sqlite_connections",
    "close_sqlite_connection",
    "get_sqlite_schema",
    "preview_sqlite_schema_sync",
    "plan_sqlite_create_table",
    "create_sqlite_table",
    "plan_sqlite_schema_change",
    "commit_sqlite_schema_change",
    "start_sqlite_query",
    "poll_sqlite_query",
    "cancel_sqlite_query",
    "open_sqlite_table_result",
    "get_sqlite_result_page",
    "close_sqlite_result",
    "export_sqlite_selection",
    "export_remote_result",
    "save_workbench_file",
    "open_sql_document",
    "commit_sqlite_edit",
    "cancel_sqlite_edit",
    "pick_sqlite_tool_file",
    "start_sqlite_tool",
    "list_sqlite_tools",
    "cancel_sqlite_tool",
    "open_remote_connection",
    "test_remote_connection",
    "list_remote_connections",
    "close_remote_connection",
    "get_remote_schema",
    "preview_remote_schema_sync",
    "get_remote_definition",
    "start_remote_query",
    "poll_remote_query",
    "cancel_remote_query",
    "get_remote_result_page",
    "browse_remote_table",
    "preview_remote_jsonl",
    "apply_remote_jsonl",
    "choose_ssh_file",
    "plan_mysql_ddl",
    "apply_mysql_ddl",
    "edit_mysql_table",
    "plan_postgres_ddl",
    "apply_postgres_ddl",
    "edit_postgres_table",
];

test("only approved IPC commands are registered", () => {
    const source = read("src-tauri/src/lib.rs");

    const handler = source.match(
        /generate_handler!\s*\[([\s\S]*?)\]/,
    );

    assert.ok(handler, "Tauri command handler is missing");

    const registered = [
        ...handler[1].matchAll(
            /(?:[a-z_]+::)+(\w+)/g,
        ),
    ].map((match) => match[1]);

    assert.deepEqual(registered, commands);
    assert.doesNotMatch(source, /\bfn\s+greet\b/);
});

test("command permissions remain restricted", () => {
    const capability = JSON.parse(
        read("src-tauri/capabilities/default.json"),
    );

    const expected = commands
        .map((command) => `allow-${command.replaceAll("_", "-")}`)
        .concat("dialog:allow-open", "core:window:allow-destroy", "core:event:allow-listen", "core:event:allow-unlisten")
        .sort();

    assert.deepEqual(capability.windows, ["main"]);
    assert.deepEqual([...capability.permissions].sort(), expected);

    const build = read("src-tauri/build.rs");

    for (const command of commands) {
        assert.ok(
            build.includes(`"${command}"`),
            `Missing command manifest entry: ${command}`,
        );
    }
});

test("production CSP restricts script execution", () => {
    const config = JSON.parse(
        read("src-tauri/tauri.conf.json"),
    );

    const security = config.app.security;

    assert.deepEqual(security.capabilities, ["default"]);

    assert.equal(security.csp["script-src"], "'self'");
    assert.match(security.csp["connect-src"], /\bipc:/);
    assert.match(
        security.csp["connect-src"],
        /http:\/\/ipc\.localhost/,
    );

    assert.doesNotMatch(
        security.csp["script-src"],
        /unsafe-inline|unsafe-eval/,
    );

    assert.notEqual(security.csp, null);
});

test("opener plugin is not enabled", () => {
    const manifest = read("src-tauri/Cargo.toml");
    const packageJson = JSON.parse(read("package.json"));

    assert.doesNotMatch(manifest, /tauri-plugin-opener/);

    assert.equal(
        packageJson.dependencies?.["@tauri-apps/plugin-opener"],
        undefined,
    );
});
