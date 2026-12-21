//! Automatic updates on desktops, through `tauri-plugin-updater`.
//!
//! The app asks a static `latest.json` (published with each GitHub release) whether a newer
//! version exists. Every update is signed with the project's minisign key, whose public half is
//! in `tauri.conf.json`; the plugin refuses anything that does not verify. Until that key is
//! configured, checking reports [`UpdateError::NotConfigured`] and the UI hides the feature.

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::UpdaterExt;

/// A newer version that can be installed.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct UpdateInfo {
    pub version: String,
    /// Release notes, as written in the release.
    pub notes: Option<String>,
}

/// How far the download of an update is, sent as `update-progress`.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgressEvent {
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// Why updates are unavailable.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", content = "message", rename_all = "kebab-case")]
pub enum UpdateError {
    /// This build has no signing key configured, so it cannot verify updates.
    NotConfigured,
    /// The check or the download failed (offline, server error, bad signature).
    Failed(String),
}

impl From<tauri_plugin_updater::Error> for UpdateError {
    fn from(error: tauri_plugin_updater::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

fn configured(app: &AppHandle) -> bool {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|updater| updater.get("pubkey"))
        .and_then(|key| key.as_str())
        .is_some_and(|key| !key.trim().is_empty())
}

async fn find(app: &AppHandle) -> Result<Option<tauri_plugin_updater::Update>, UpdateError> {
    if !configured(app) {
        return Err(UpdateError::NotConfigured);
    }
    Ok(app.updater()?.check().await?)
}

/// Asks the release server whether a newer version exists.
#[tauri::command]
pub async fn check_update(app: AppHandle) -> Result<Option<UpdateInfo>, UpdateError> {
    let update = find(&app).await?;
    Ok(update.map(|update| UpdateInfo { version: update.version, notes: update.body }))
}

/// Downloads and installs the newest version, reporting progress, then restarts the app. On
/// Windows the installer closes the app itself.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), UpdateError> {
    let Some(update) = find(&app).await? else {
        return Ok(());
    };
    let mut downloaded = 0_u64;
    update
        .download_and_install(
            |chunk, total| {
                downloaded += chunk as u64;
                let _ = app.emit("update-progress", UpdateProgressEvent { downloaded, total });
            },
            || {},
        )
        .await?;
    app.restart()
}
