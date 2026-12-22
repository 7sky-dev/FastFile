//! Engine lifecycle and the bridge between engine callbacks and the UI.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use fastfile_core::messages::{DeviceType, FileMeta};
use fastfile_core::progress::Progress;
use fastfile_core::service::local_device;
use fastfile_core::transfer::OfferDetails;
use fastfile_core::{Decision, ErrorKind, Event, FastFile, FastFileConfig, IncomingRequest, ReceiveResult};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::history::{End, History, HistoryEntry, Started};
use crate::platform;
use crate::settings::Settings;
use crate::texts::{Texts, format_bytes};

/// How long an incoming request waits for the user before it is declined automatically
/// (shorter than the sender's own decision timeout).
const DECISION_WINDOW: Duration = Duration::from_secs(110);

/// Pending one-shot answers, keyed by request or transfer id.
pub type Pending<T> = Arc<Mutex<HashMap<String, oneshot::Sender<T>>>>;

pub struct AppState {
    pub engine: FastFile,
    pub settings: Arc<Mutex<Settings>>,
    /// Answers to incoming transfer requests (accept / decline).
    pub incoming: Pending<bool>,
    /// Answers to "do the pairing codes match?" for outgoing transfers.
    pub pairing: Pending<bool>,
    /// Cancellation of outgoing transfers.
    pub sends: Arc<Mutex<HashMap<String, CancellationToken>>>,
    pub recorder: Arc<Recorder>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PeerSummary {
    pub fingerprint: String,
    pub alias: String,
    pub device_type: DeviceType,
    pub platform: String,
}

/// `incoming-request` (needs an answer) and `incoming-accepted` (auto-accepted, trusted device).
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct IncomingRequestEvent {
    pub id: String,
    pub peer: PeerSummary,
    /// A text and/or photo previews follow as `incoming-details` (from a new device: once its
    /// user has confirmed the pairing code).
    pub has_details: bool,
    pub files: Vec<FileMeta>,
    #[cfg_attr(test, ts(type = "number"))]
    pub total_bytes: u64,
    /// Already here from an interrupted transfer; only the rest will be sent.
    #[cfg_attr(test, ts(type = "number"))]
    pub resumable_bytes: u64,
    pub sas: String,
    pub trusted: bool,
}

/// `incoming-details`: the text and photo previews of an offer.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct IncomingDetailsEvent {
    pub id: String,
    #[serde(flatten)]
    pub details: OfferDetails,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ReceiveProgressEvent {
    pub transfer_id: String,
    #[serde(flatten)]
    pub progress: Progress,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ReceiveCompletedEvent {
    pub peer: PeerSummary,
    pub result: ReceiveResult,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ReceiveFailedEvent {
    pub peer: Option<PeerSummary>,
    /// `None` when the connection failed before the offer.
    pub transfer_id: Option<String>,
    pub error: String,
    pub kind: ErrorKind,
}

impl AppState {
    pub async fn start(app: AppHandle) -> fastfile_core::Result<Self> {
        let home = platform::home(&app);
        let settings = Settings::load(home.directory());
        let device = local_device(settings.alias.clone(), platform::DEVICE_TYPE);
        let downloads =
            settings.download_directory.clone().unwrap_or_else(|| platform::default_download_directory(&app));
        let config = FastFileConfig { home, ..FastFileConfig::new(device, downloads) };

        let history = History::load(config.home.directory());
        let settings = Arc::new(Mutex::new(settings));
        let recorder = Arc::new(Recorder::new(app.clone(), history, Arc::clone(&settings)));
        let incoming: Pending<bool> = Arc::default();
        let on_incoming = {
            let app = app.clone();
            let incoming = Arc::clone(&incoming);
            let settings = Arc::clone(&settings);
            let recorder = Arc::clone(&recorder);
            move |request: IncomingRequest| {
                let settings = lock(&settings).clone();
                let auto_accept = request.trusted && settings.auto_accept_trusted;
                recorder.start(&request.transfer.transfer_id, started_from(&request));
                ask_user(
                    app.clone(),
                    Arc::clone(&incoming),
                    request,
                    auto_accept,
                    settings.notifications,
                    Texts::of(&settings),
                )
            }
        };
        let (engine, events) = FastFile::new(config, on_incoming).await?;
        engine.start().await?;
        tauri::async_runtime::spawn(forward_events(app, events, Arc::clone(&settings), Arc::clone(&recorder)));

        Ok(Self { engine, settings, incoming, pairing: Arc::default(), sends: Arc::default(), recorder })
    }
}

/// Shows the request in the UI and waits for the answer from `respond_incoming`.
async fn ask_user(
    app: AppHandle,
    pending: Pending<bool>,
    request: IncomingRequest,
    auto_accept: bool,
    notify: bool,
    texts: Texts,
) -> Decision {
    let id = request.transfer.transfer_id.clone();
    let peer = &request.transfer.peer;
    let event = IncomingRequestEvent {
        id: id.clone(),
        peer: summarize(peer),
        has_details: request.transfer.has_details,
        files: request.transfer.files.clone(),
        total_bytes: request.transfer.total_bytes,
        resumable_bytes: request.transfer.resumable_bytes,
        sas: request.sas.clone(),
        trusted: request.trusted,
    };

    if auto_accept {
        let _ = app.emit("incoming-accepted", &event);
        return Decision::Accept;
    }

    let (answer, receiver) = oneshot::channel();
    lock(&pending).insert(id.clone(), answer);
    // Removes the entry however this future ends (answered, timed out, or dropped because the
    // sender cancelled), so nothing leaks.
    let _cleanup = Cleanup { pending: Arc::clone(&pending), id };

    if app.emit("incoming-request", &event).is_err() {
        return Decision::Reject("the app could not show the request".into());
    }
    if notify && !window_focused(&app) {
        let body = if event.files.is_empty() {
            texts.text_coming().to_owned()
        } else {
            texts.incoming_body(event.files.len(), &format_bytes(event.total_bytes))
        };
        notification(&app, &texts.incoming_title(&event.peer.alias), &body);
    }
    show_window(&app);

    match tokio::time::timeout(DECISION_WINDOW, receiver).await {
        Ok(Ok(true)) => Decision::Accept,
        Ok(Ok(false)) => Decision::Reject("declined by the user".into()),
        Ok(Err(_)) | Err(_) => Decision::Reject("no answer from the user".into()),
    }
}

struct Cleanup<T> {
    pending: Pending<T>,
    id: String,
}

impl<T> Drop for Cleanup<T> {
    fn drop(&mut self) {
        lock(&self.pending).remove(&self.id);
    }
}

pub fn summarize(peer: &fastfile_core::handshake::PeerIdentity) -> PeerSummary {
    PeerSummary {
        fingerprint: peer.fingerprint.to_string(),
        alias: peer.device.alias.clone(),
        device_type: peer.device.device_type,
        platform: peer.device.platform.clone(),
    }
}

/// Engine events → front-end events (and notifications while the window is in the background).
async fn forward_events(
    app: AppHandle,
    mut events: tokio::sync::mpsc::UnboundedReceiver<Event>,
    settings: Arc<Mutex<Settings>>,
    recorder: Arc<Recorder>,
) {
    while let Some(event) = events.recv().await {
        let (notify, texts) = {
            let settings = lock(&settings);
            (settings.notifications, Texts::of(&settings))
        };
        let notify = notify && !window_focused(&app);
        let _ = match event {
            Event::PeerFound(peer) => app.emit("peer-found", peer),
            Event::PeerUpdated(peer) => app.emit("peer-updated", peer),
            Event::PeerLost(peer) => app.emit("peer-lost", peer.fingerprint),
            Event::IncomingDetails { transfer_id, details } => {
                recorder.details(&transfer_id, details.text.clone());
                app.emit("incoming-details", IncomingDetailsEvent { id: transfer_id, details })
            }
            Event::ReceiveProgress { transfer_id, progress, .. } => {
                app.emit("receive-progress", ReceiveProgressEvent { transfer_id, progress })
            }
            Event::ReceiveCompleted { peer, result } => {
                if let (true, ReceiveResult::Completed { files, total_bytes, text, .. }) = (notify, &result) {
                    let body = match text {
                        Some(text) if files.is_empty() => texts.text_body(text),
                        _ => texts.received_body(files.len(), &format_bytes(*total_bytes)),
                    };
                    notification(&app, &texts.received_title(&peer.device.alias), &body);
                }
                recorder.received(&result);
                app.emit("receive-completed", ReceiveCompletedEvent { peer: summarize(&peer), result })
            }
            Event::Paired { peer } => app.emit("paired", summarize(&peer)),
            Event::ReceiveFailed { peer, transfer_id, error, kind } => {
                if notify && transfer_id.is_some() && kind != ErrorKind::Cancelled {
                    notification(&app, texts.failed_title(), &error);
                }
                if let Some(id) = &transfer_id {
                    recorder.finish(id, End::failed(kind, error.clone()));
                }
                app.emit(
                    "receive-failed",
                    ReceiveFailedEvent { peer: peer.as_ref().map(summarize), transfer_id, error, kind },
                )
            }
        };
    }
}

/// What the history needs to know about an incoming transfer when it is offered.
fn started_from(request: &IncomingRequest) -> Started {
    let transfer = &request.transfer;
    Started::incoming(summarize(&transfer.peer), &transfer.files, None, transfer.total_bytes)
}

/// Writes finished transfers to the history and tells the UI. Incoming transfers are noted
/// when offered and written when they end; outgoing ones are written in one go.
pub struct Recorder {
    app: AppHandle,
    history: History,
    settings: Arc<Mutex<Settings>>,
    started: Mutex<HashMap<String, Started>>,
}

impl Recorder {
    fn new(app: AppHandle, history: History, settings: Arc<Mutex<Settings>>) -> Self {
        Self { app, history, settings, started: Mutex::default() }
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    fn start(&self, id: &str, started: Started) {
        lock(&self.started).insert(id.to_owned(), started);
    }

    /// The offer's text arrived (after the offer itself).
    fn details(&self, id: &str, text: Option<String>) {
        if let Some(started) = lock(&self.started).get_mut(id) {
            started.text = text;
        }
    }

    fn received(&self, result: &ReceiveResult) {
        match result {
            ReceiveResult::Rejected { transfer_id } => {
                self.finish(transfer_id, End { outcome: crate::history::Outcome::Declined, ..End::default() });
            }
            ReceiveResult::Completed { transfer_id, files, duration_secs, .. } => {
                let saved_path = files.iter().find_map(|file| file.path.clone());
                self.finish(transfer_id, End { saved_path, duration_secs: Some(*duration_secs), ..End::default() });
            }
        }
    }

    pub fn finish(&self, id: &str, end: End) {
        let Some(started) = lock(&self.started).remove(id) else { return };
        self.write(started.finish(id.to_owned(), end));
    }

    pub fn record(&self, id: &str, started: Started, end: End) {
        self.write(started.finish(id.to_owned(), end));
    }

    fn write(&self, entry: HistoryEntry) {
        if !lock(&self.settings).keep_history {
            return;
        }
        // Best effort: a full disk must not break transfers.
        let _ = self.history.add(entry.clone());
        let _ = self.app.emit("history-added", entry);
    }
}

fn notification(app: &AppHandle, title: &str, body: &str) {
    // Best effort: a desktop without a notification service simply shows nothing.
    let _ = app.notification().builder().title(title).body(body).show();
}

fn window_focused(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|window| window.is_focused().unwrap_or(false))
}

/// Brings the window back from the tray or from behind other windows.
pub fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        #[cfg(desktop)]
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
