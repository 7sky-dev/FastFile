//! FastFile desktop (and mobile) shell.
//!
//! A thin adapter: the engine lives in `fastfile-core`. This crate exposes it to the React UI as
//! Tauri commands, forwards engine events to the front end, and adds what only a desktop app
//! has: a tray icon, notifications, settings and the OS keychain. The same crate builds the
//! Android and iOS apps; [`platform`] holds what differs. See `docs/ARCHITECTURE.md`.

#[cfg(desktop)]
mod clipboard;
mod commands;
mod history;
mod platform;
mod settings;
#[cfg(target_os = "android")]
mod share;
mod state;
mod texts;
#[cfg(desktop)]
mod tray;
#[cfg(desktop)]
mod updater;

#[cfg(test)]
mod bindings;

use tauri::Manager;

use crate::state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Must come first: a second launch just brings the running app forward.
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, _, _| state::show_window(app)))
        .plugin(tauri_plugin_updater::Builder::new().build());
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init()).plugin(tauri_plugin_fs::init());
    #[cfg(target_os = "android")]
    let builder = builder.plugin(share::init());

    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let state = tauri::async_runtime::block_on(AppState::start(handle))?;
            #[cfg(desktop)]
            tray::create(app.handle(), texts::Texts::of(&state::lock(&state.settings)))?;
            app.manage(state);
            Ok(())
        })
        .on_window_event(|window, event| {
            // With "keep running in the tray", closing only hides the window, so the device stays
            // visible to others and can still receive.
            #[cfg(desktop)]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                if state::lock(&state.settings).close_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
            #[cfg(mobile)]
            let _ = (window, event);
        })
        .invoke_handler(handlers())
        .run(tauri::generate_context!())
        .expect("error while running FastFile");
}

/// The commands the UI may call. Updates exist only on desktops.
macro_rules! commands {
    ($($extra:path),*) => {
        tauri::generate_handler![
            commands::identity,
            commands::peers,
            commands::send,
            commands::history,
            commands::clear_history,
            commands::cancel_send,
            commands::confirm_pairing,
            commands::respond_incoming,
            commands::cancel_receive,
            commands::trusted_devices,
            commands::untrust,
            commands::get_settings,
            commands::save_settings,
            commands::start_pairing,
            commands::stop_pairing,
            commands::pair,
            commands::display_names,
            commands::shared_files,
            commands::reveal,
            commands::open_downloads,
            commands::open_link,
            $($extra),*
        ]
    };
}

fn handlers() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    #[cfg(desktop)]
    return commands!(updater::check_update, updater::install_update, clipboard::paste_image);
    #[cfg(mobile)]
    return commands!();
}
