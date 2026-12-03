fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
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
            "plan_sqlite_create_table",
            "create_sqlite_table",
            "start_sqlite_query",
            "poll_sqlite_query",
            "cancel_sqlite_query",
            "open_sqlite_table_result",
            "get_sqlite_result_page",
            "close_sqlite_result",
            "export_sqlite_selection",
            "commit_sqlite_edit",
            "cancel_sqlite_edit",
        ]),
    ))
    .expect("failed to generate Tauri application permissions");
}
