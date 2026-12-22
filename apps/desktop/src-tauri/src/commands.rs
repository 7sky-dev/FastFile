//! Commands the React UI can call with `invoke()`. Errors are returned as display strings,
//! except for transfers, which carry an [`ErrorKind`] so the UI can tell "declined" from "failed".

// Tauri deserializes command arguments into owned values, so taking them by value is required.
#![allow(clippy::needless_pass_by_value)]

use std::net::SocketAddr;
use std::path::{Component, PathBuf};
use std::sync::Arc;

use fastfile_core::discovery::DiscoveredPeer;
use fastfile_core::home::KeyLocation;
use fastfile_core::messages::DeviceType;
use fastfile_core::pairing::PairingInvite;
use fastfile_core::progress::Progress;
use fastfile_core::service::local_device;
use fastfile_core::{ErrorKind, Fingerprint, SendRequest, SendState, SendSummary};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::history::{Direction, End, HistoryEntry, Started};
use crate::platform;
use crate::settings::Settings;
use crate::state::{AppState, PeerSummary, lock, summarize};

type CommandResult<T> = Result<T, String>;

/// A failed transfer, with a category the UI can react to.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TransferError {
    kind: ErrorKind,
    message: String,
}

impl From<fastfile_core::Error> for TransferError {
    fn from(error: fastfile_core::Error) -> Self {
        Self { kind: error.kind(), message: error.to_string() }
    }
}

impl TransferError {
    fn other(kind: ErrorKind, message: &str) -> Self {
        Self { kind, message: message.to_owned() }
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    alias: String,
    fingerprint: String,
    platform: String,
    #[cfg_attr(test, ts(type = "string"))]
    download_directory: PathBuf,
    key_location: KeyLocation,
}

#[tauri::command]
pub fn identity(state: State<'_, AppState>) -> Identity {
    let engine = &state.engine;
    let device = engine.device();
    Identity {
        alias: device.alias,
        fingerprint: engine.fingerprint().to_string(),
        platform: device.platform,
        download_directory: engine.download_directory(),
        key_location: engine.key_location(),
    }
}

#[tauri::command]
pub async fn peers(state: State<'_, AppState>) -> CommandResult<Vec<DiscoveredPeer>> {
    Ok(state.engine.peers().await)
}

#[derive(Debug, Serialize, Clone)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PairingRequestEvent {
    transfer_id: String,
    peer: PeerSummary,
    sas: String,
}

#[derive(Debug, Serialize, Clone)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SendStateEvent {
    transfer_id: String,
    state: SendState,
}

#[derive(Debug, Serialize, Clone)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SendProgressEvent {
    transfer_id: String,
    #[serde(flatten)]
    progress: Progress,
}

/// Sends files, folders and/or a text message to a discovered device. `transfer_id` is chosen by
/// the UI so it can match the progress events and cancel the transfer. Each finished transfer
/// is written to the history.
#[tauri::command]
pub async fn send(
    app: AppHandle,
    state: State<'_, AppState>,
    transfer_id: String,
    fingerprint: String,
    paths: Vec<String>,
    text: Option<String>,
) -> Result<SendSummary, TransferError> {
    let peer = find_peer(&state, &fingerprint).await?;
    let started = Started {
        direction: Direction::Outgoing,
        peer: PeerSummary {
            fingerprint: peer.fingerprint.to_string(),
            alias: peer.device.alias.clone(),
            device_type: peer.device.device_type,
            platform: peer.device.platform.clone(),
        },
        items: paths.iter().map(|path| platform::display_name(&app, path)).collect(),
        file_count: paths.len(),
        text: text.clone(),
        total_bytes: 0,
    };
    let result = send_to(&app, &state, &transfer_id, &peer, paths, text).await;
    let end = match &result {
        Ok(summary) => {
            End { duration_secs: Some(summary.duration_secs), total_bytes: Some(summary.total_bytes), ..End::default() }
        }
        Err(error) => End::failed(error.kind, error.message.clone()),
    };
    let file_count = result.as_ref().map_or(started.file_count, |summary| summary.files.len());
    state.recorder.record(&transfer_id, Started { file_count, ..started }, end);
    result
}

async fn find_peer(state: &AppState, fingerprint: &str) -> Result<DiscoveredPeer, TransferError> {
    let fingerprint = Fingerprint::parse(fingerprint)
        .ok_or_else(|| TransferError::other(ErrorKind::Protocol, "invalid fingerprint"))?;
    state
        .engine
        .peers()
        .await
        .into_iter()
        .find(|peer| peer.fingerprint == fingerprint)
        .ok_or_else(|| TransferError::other(ErrorKind::Connection, "the device is no longer on the network"))
}

async fn send_to(
    app: &AppHandle,
    state: &AppState,
    transfer_id: &str,
    peer: &DiscoveredPeer,
    paths: Vec<String>,
    text: Option<String>,
) -> Result<SendSummary, TransferError> {
    let transfer_id = transfer_id.to_owned();
    let cancel = CancellationToken::new();
    lock(&state.sends).insert(transfer_id.clone(), cancel.clone());

    // When the receiver is new, show the pairing code and wait for `confirm_pairing`.
    let pairing = Arc::clone(&state.pairing);
    let confirm = {
        let app = app.clone();
        let id = transfer_id.clone();
        move |peer: fastfile_core::handshake::PeerIdentity, sas: String| async move {
            let (answer, receiver) = oneshot::channel();
            lock(&pairing).insert(id.clone(), answer);
            let request = PairingRequestEvent { transfer_id: id.clone(), peer: summarize(&peer), sas };
            let shown = app.emit("pairing-request", request);
            let confirmed = shown.is_ok() && receiver.await.unwrap_or(false);
            lock(&pairing).remove(&id);
            confirmed
        }
    };
    let emit_state = |state| {
        let _ = app.emit("send-state", SendStateEvent { transfer_id: transfer_id.clone(), state });
    };
    let emit_progress = |progress| {
        let _ = app.emit("send-progress", SendProgressEvent { transfer_id: transfer_id.clone(), progress });
    };

    let files = match platform::file_sources(app, paths).await {
        Ok(files) => files,
        Err(error) => {
            lock(&state.sends).remove(&transfer_id);
            return Err(error.into());
        }
    };
    let request = SendRequest {
        address: SocketAddr::new(peer.address, peer.port),
        expected_fingerprint: Some(peer.fingerprint.clone()),
        files,
        text,
    };
    let result = state.engine.send(request, confirm, &cancel, emit_state, emit_progress).await;
    lock(&state.sends).remove(&transfer_id);
    result.map_err(TransferError::from)
}

/// Finished transfers, newest first.
#[tauri::command]
pub fn history(state: State<'_, AppState>) -> Vec<HistoryEntry> {
    state.recorder.history().entries()
}

#[tauri::command]
pub fn clear_history(state: State<'_, AppState>) -> CommandResult<()> {
    state.recorder.history().clear().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn cancel_send(state: State<'_, AppState>, transfer_id: String) {
    if let Some(token) = lock(&state.sends).get(&transfer_id) {
        token.cancel();
    }
    // A transfer waiting on the pairing question is cancelled by answering "no".
    if let Some(answer) = lock(&state.pairing).remove(&transfer_id) {
        let _ = answer.send(false);
    }
}

#[tauri::command]
pub fn confirm_pairing(state: State<'_, AppState>, transfer_id: String, confirmed: bool) {
    if let Some(answer) = lock(&state.pairing).remove(&transfer_id) {
        let _ = answer.send(confirmed);
    }
}

#[tauri::command]
pub fn respond_incoming(state: State<'_, AppState>, id: String, accept: bool) {
    if let Some(answer) = lock(&state.incoming).remove(&id) {
        let _ = answer.send(accept);
    }
}

#[tauri::command]
pub fn cancel_receive(state: State<'_, AppState>, transfer_id: String) -> bool {
    state.engine.cancel_receive(&transfer_id)
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TrustedDevice {
    fingerprint: String,
    alias: String,
    device_type: DeviceType,
    added_at: String,
}

#[tauri::command]
pub async fn trusted_devices(state: State<'_, AppState>) -> CommandResult<Vec<TrustedDevice>> {
    let devices = state.engine.home().trusted_devices().await.map_err(|error| error.to_string())?;
    Ok(devices
        .into_iter()
        .map(|(fingerprint, device)| TrustedDevice {
            fingerprint: fingerprint.to_string(),
            alias: device.alias,
            device_type: device.device_type,
            added_at: device.added_at,
        })
        .collect())
}

#[tauri::command]
pub async fn untrust(state: State<'_, AppState>, fingerprint: String) -> CommandResult<bool> {
    state.engine.home().untrust(&fingerprint).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    lock(&state.settings).clone()
}

/// Validates, applies (rename, new download folder) and stores the settings. Returns them as
/// saved, e.g. with the alias trimmed.
#[tauri::command]
pub async fn save_settings(app: AppHandle, state: State<'_, AppState>, settings: Settings) -> CommandResult<Settings> {
    let settings = settings.validated()?;
    let alias = settings.alias.clone().unwrap_or_else(|| local_device(None, platform::DEVICE_TYPE).alias);
    let downloads = settings.download_directory.clone().unwrap_or_else(|| platform::default_download_directory(&app));
    state.engine.update(Some(alias), Some(downloads)).await.map_err(|error| error.to_string())?;
    settings.save(state.engine.home().directory()).map_err(|error| error.to_string())?;
    let previous = std::mem::replace(&mut *lock(&state.settings), settings.clone());
    #[cfg(desktop)]
    if previous.language != settings.language {
        // The settings are saved; a tray left in the old language is not worth an error.
        let _ = crate::tray::translate(&app, crate::texts::Texts::of(&settings));
    }
    #[cfg(mobile)]
    drop(previous);
    Ok(settings)
}

/// A QR code that another device scans to pair with this one.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PairingQr {
    link: String,
    /// The QR code as an SVG document, ready to inline.
    svg: String,
}

/// Shows a fresh one-time QR code (valid for 10 minutes). Opening it again replaces the old one.
#[tauri::command]
pub async fn start_pairing(state: State<'_, AppState>) -> CommandResult<PairingQr> {
    let invite = state.engine.invite().await.map_err(|error| error.to_string())?;
    let link = invite.to_link();
    let code = qrcode::QrCode::new(link.as_bytes()).map_err(|error| error.to_string())?;
    let svg = code
        .render::<qrcode::render::svg::Color<'_>>()
        .quiet_zone(false)
        .dark_color(qrcode::render::svg::Color("currentColor"))
        .light_color(qrcode::render::svg::Color("transparent"))
        .build();
    Ok(PairingQr { link, svg })
}

/// The QR code was closed: its token stops working.
#[tauri::command]
pub fn stop_pairing(state: State<'_, AppState>) {
    state.engine.withdraw_invite();
}

/// Pairs with the device whose QR code was scanned (or whose link was pasted).
#[tauri::command]
pub async fn pair(state: State<'_, AppState>, link: String) -> Result<PeerSummary, TransferError> {
    let invite = PairingInvite::parse(&link)
        .ok_or_else(|| TransferError::other(ErrorKind::Protocol, "this is not a FastFile QR code"))?;
    let peer = state.engine.pair(&invite).await?;
    Ok(summarize(&peer))
}

/// Files other apps shared with FastFile ("Share → FastFile" on Android) since the last call.
#[tauri::command]
pub fn shared_files(app: AppHandle) -> Vec<String> {
    #[cfg(target_os = "android")]
    return crate::share::take(&app);
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Vec::new()
    }
}

#[tauri::command]
pub fn display_names(app: AppHandle, paths: Vec<String>) -> Vec<String> {
    paths.iter().map(|path| platform::display_name(&app, path)).collect()
}

/// Shows a received file in the system file manager. Only paths inside the download folder are
/// allowed, so the UI cannot be used to open arbitrary locations.
#[tauri::command]
pub fn reveal(app: AppHandle, state: State<'_, AppState>, path: PathBuf) -> CommandResult<()> {
    let downloads = state.engine.download_directory();
    let inside = path.starts_with(&downloads) && !path.components().any(|part| part == Component::ParentDir);
    if !inside {
        return Err("only received files can be shown".into());
    }
    app.opener().reveal_item_in_dir(&path).map_err(|error| error.to_string())
}

/// Opens a link from a received text in the browser. Only web links: a text from another device
/// must not be able to start programs or open local files.
#[tauri::command]
pub fn open_link(app: AppHandle, url: String) -> CommandResult<()> {
    let url = url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) || url.chars().any(char::is_whitespace) {
        return Err("only web links can be opened".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn open_downloads(app: AppHandle, state: State<'_, AppState>) -> CommandResult<()> {
    open_download_folder(&app, &state.engine.download_directory())
}

pub fn open_download_folder(app: &AppHandle, downloads: &std::path::Path) -> CommandResult<()> {
    std::fs::create_dir_all(downloads).map_err(|error| error.to_string())?;
    app.opener().open_path(downloads.to_string_lossy(), None::<&str>).map_err(|error| error.to_string())
}
