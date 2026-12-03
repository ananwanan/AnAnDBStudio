mod commands;
mod connections;
mod desktop;
mod diagnostics;
mod driver_registry;
pub mod error;
mod remote_connections;
mod remote_import;
mod ssh_connections;

use std::sync::Arc;
#[cfg(target_os = "macos")]
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    diagnostics::install_panic_hook();
    let builder = tauri::Builder::default();
    #[cfg(feature = "signed-updater")]
    let builder = if commands::updates::updates_enabled() {
        builder.plugin(tauri_plugin_updater::Builder::new().build())
    } else {
        builder
    };
    let application = builder
        .setup(desktop::setup)
        .manage(commands::updates::UpdateState::default())
        .plugin(tauri_plugin_dialog::init())
        .manage(Arc::new(connections::ConnectionManager::default()))
        .manage(Arc::new(commands::tools::ToolFiles::default()))
        .manage(Arc::new(
            anandb_driver_sqlite::tools::TaskRegistry::default(),
        ))
        .manage(Arc::new(ssh_connections::SshFiles::default()))
        .manage(Arc::new(remote_connections::RemoteManager::default()))
        .manage(Arc::new(commands::remote_import::RemoteImports::default()))
        .invoke_handler(tauri::generate_handler![
            commands::app_info::get_app_info,
            commands::updates::get_app_update_status,
            commands::updates::check_app_update,
            commands::updates::download_app_update,
            commands::updates::install_app_update,
            commands::app_info::check_ipc_protocol,
            commands::connections::open_sqlite_connection,
            commands::connections::list_sqlite_connections,
            commands::connections::close_sqlite_connection,
            commands::connections::get_sqlite_schema,
            commands::schema_compare::preview_sqlite_schema_sync,
            commands::connections::plan_sqlite_create_table,
            commands::connections::create_sqlite_table,
            commands::connections::plan_sqlite_schema_change,
            commands::connections::commit_sqlite_schema_change,
            commands::connections::start_sqlite_query,
            commands::connections::poll_sqlite_query,
            commands::connections::cancel_sqlite_query,
            commands::connections::open_sqlite_table_result,
            commands::connections::get_sqlite_result_page,
            commands::connections::close_sqlite_result,
            commands::export::export_sqlite_selection,
            commands::export::export_remote_result,
            commands::workbench_files::save_workbench_file,
            commands::workbench_files::open_sql_document,
            commands::connections::commit_sqlite_edit,
            commands::connections::cancel_sqlite_edit,
            commands::tools::pick_sqlite_tool_file,
            commands::tools::start_sqlite_tool,
            commands::tools::list_sqlite_tools,
            commands::tools::cancel_sqlite_tool,
            commands::remote::open_remote_connection,
            commands::remote::test_remote_connection,
            commands::remote::list_remote_connections,
            commands::remote::close_remote_connection,
            commands::remote::get_remote_schema,
            commands::remote_schema_sync::preview_remote_schema_sync,
            commands::remote::get_remote_definition,
            commands::remote::start_remote_query,
            commands::remote::poll_remote_query,
            commands::remote::cancel_remote_query,
            commands::remote::get_remote_result_page,
            commands::remote::browse_remote_table,
            commands::remote_import::preview_remote_jsonl,
            commands::remote_import::apply_remote_jsonl,
            ssh_connections::choose_ssh_file,
            commands::mysql::plan_mysql_ddl,
            commands::mysql::apply_mysql_ddl,
            commands::mysql::edit_mysql_table,
            commands::postgres::plan_postgres_ddl,
            commands::postgres::apply_postgres_ddl,
            commands::postgres::edit_postgres_table,
        ])
        .build(tauri::generate_context!());
    match application {
        Ok(application) => application.run(|app, event| match event {
            #[cfg(target_os = "macos")]
            tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } => {
                if let Some(window) = app.get_webview_window("main") {
                    // Route the native Quit action through the edit guard on window close.
                    api.prevent_exit();
                    let _ = window.close();
                }
            }
            tauri::RunEvent::Exit => {
                desktop::close_database_connections(app);
                diagnostics::record(diagnostics::Event::Stopped);
            }
            _ => {}
        }),
        Err(_) => {
            diagnostics::record(diagnostics::Event::StartupFailed);
            eprintln!("AnAnDB Studio could not start.");
            std::process::exit(1);
        }
    }
}
