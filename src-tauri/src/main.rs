#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod commands;
mod git_engine;
pub mod models;
mod net_commands;
pub mod package;
mod retention;
pub mod shell_cmd;
mod state;
mod storage;
mod sync;
mod terminal;
pub mod transport;
#[cfg(windows)]
mod windows_key;

use tauri::{Emitter, Manager, WebviewWindowBuilder};
fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(commands::Session::default())
        .on_window_event(|w, e| {
            if let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = e {
                commands::dropped(w.app_handle().clone(), paths.clone());
            }
        })
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let store = state::Store::desktop(&dir)?;
            let handle = app.handle().clone();
            app.manage(transport::network::Network::new(
                store.clone(),
                std::sync::Arc::new(move |event| {
                    let _ = handle.emit_to("main", "network-update", event);
                }),
            )?);
            app.manage(store);
            WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?
                .on_navigation(|url| {
                    matches!(
                        (url.scheme(), url.host_str(), url.port()),
                        ("tauri", Some("localhost"), None)
                            | ("http", Some("tauri.localhost"), None)
                    ) || (tauri::is_dev() && url.as_str().starts_with("http://127.0.0.1:1420/"))
                })
                .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
                .build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::diagnostics,
            commands::set_role,
            commands::operation,
            commands::cancel,
            net_commands::network
        ])
        .run(tauri::generate_context!())
        .expect("VDI Bridge startup");
}
#[cfg(test)]
mod integration_tests;
