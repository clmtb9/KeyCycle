#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod config_gen;
mod secrets;

use tauri::{Manager, RunEvent, WindowEvent};

fn main() {
    let app = tauri::Builder::default()
        .manage(commands::ProxyState::new())
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::save_config,
            commands::set_api_key,
            commands::delete_api_key,
            commands::start_proxy,
            commands::stop_proxy,
            commands::check_health,
            commands::verify_models,
        ])
        .on_window_event(|w, ev| {
            if let WindowEvent::CloseRequested { .. } = ev {
                let st = w.app_handle().state::<commands::ProxyState>().inner().clone();
                tauri::async_runtime::block_on(commands::kill_child(&st));
            }
        })
        .build(tauri::generate_context!())
        .expect("erreur au build de l'application Tauri");

    app.run(|handle, ev| {
        if let RunEvent::ExitRequested { .. } | RunEvent::Exit = ev {
            let st = handle.state::<commands::ProxyState>().inner().clone();
            tauri::async_runtime::block_on(commands::kill_child(&st));
        }
    });
}
