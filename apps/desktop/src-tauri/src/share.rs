//! "Share → FastFile" on Android: files that other apps send to us.
//!
//! `SharePlugin.kt` (in `gen/android`) collects the shared `content://` URIs from the intents;
//! the UI takes them with the `shared_files` command when it starts and whenever it comes back to
//! the screen.

use serde::Deserialize;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Runtime};

struct Share<R: Runtime>(PluginHandle<R>);

#[derive(Deserialize)]
struct Shared {
    paths: Vec<String>,
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("share")
        .setup(|app, api| {
            let handle = api.register_android_plugin("dev.fastfile.app", "SharePlugin")?;
            app.manage(Share(handle));
            Ok(())
        })
        .build()
}

/// The files shared since the last call. Each one is returned once.
pub fn take<R: Runtime>(app: &AppHandle<R>) -> Vec<String> {
    let Some(share) = app.try_state::<Share<R>>() else { return Vec::new() };
    share.0.run_mobile_plugin::<Shared>("takeShared", ()).map(|shared| shared.paths).unwrap_or_default()
}
