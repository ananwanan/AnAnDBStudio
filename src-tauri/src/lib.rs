mod commands;
mod connections;
mod desktop;
mod diagnostics;
pub mod error;

use std::sync::Arc;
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
            commands::connections::plan_sqlite_create_table,
            commands::connections::create_sqlite_table,
            commands::connections::start_sqlite_query,
            commands::connections::poll_sqlite_query,
            commands::connections::cancel_sqlite_query,
            commands::connections::open_sqlite_table_result,
            commands::connections::get_sqlite_result_page,
            commands::connections::close_sqlite_result,
            commands::export::export_sqlite_selection,
            commands::connections::commit_sqlite_edit,
            commands::connections::cancel_sqlite_edit,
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
                if !app
                    .state::<Arc<connections::ConnectionManager>>()
                    .close_all()
                {
                    diagnostics::record(diagnostics::Event::CleanupFailed);
                }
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
