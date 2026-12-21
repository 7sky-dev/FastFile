//! [`FastFile`]: the high-level engine used by the CLI and the Tauri app.
//!
//! It owns the identity, the TCP listener, discovery and the trust store, and reports
//! everything that happens as [`Event`]s, which a UI can forward to its front end.

use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};
use std::time::Duration;

use socket2::{SockRef, TcpKeepalive};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, mpsc};
use tokio_util::sync::CancellationToken;

use crate::channel::ChannelWriter;
use crate::constants::{
    CANCEL_LINGER, DISCOVERY_MULTICAST_GROUP, DISCOVERY_PORT, HANDSHAKE_TIMEOUT, MAX_CONCURRENT_RECEIVES,
    MAX_CONNECTIONS_PER_HOST, MAX_TEXT_BYTES, PARTIAL_FILE_MAX_AGE,
};
use crate::crypto::{Fingerprint, Identity};
use crate::discovery::{DiscoveredPeer, DiscoveryConfig, LanDiscovery, PeerEvent, ipv4_interfaces};
use crate::error::{Error, ErrorKind, Result};
use crate::files::{DirectorySinkFactory, FileSource, remove_stale_parts};
use crate::handshake::{HandshakeConfig, PeerIdentity, Role, handshake};
use crate::home::{Home, KeyLocation};
use crate::messages::{DeviceInfo, DeviceType, Message, is_deceptive};
use crate::pairing::{ActiveInvite, PairingInvite};
use crate::progress::Progress;
use crate::transfer::{
    Decision, IncomingTransfer, OfferDetails, Outgoing, ReceiveResult, SendState, SendSummary, receive_files,
    send_files,
};

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
pub struct FastFileConfig {
    pub home: Home,
    pub device: DeviceInfo,
    /// Where accepted files are saved.
    pub download_directory: PathBuf,
    /// TCP port for incoming transfers. 0 picks a free one; it is announced via discovery.
    pub port: u16,
    pub multicast_group: Ipv4Addr,
    pub discovery_port: u16,
    /// Offer zstd compression of the data we send (used only if the receiver agrees, and only
    /// for data that shrinks). On by default; turning it off is mostly useful for measuring.
    pub compression: bool,
}

impl FastFileConfig {
    pub fn new(device: DeviceInfo, download_directory: impl Into<PathBuf>) -> Self {
        Self {
            home: Home::default_location(),
            device,
            download_directory: download_directory.into(),
            port: 0,
            multicast_group: DISCOVERY_MULTICAST_GROUP,
            discovery_port: DISCOVERY_PORT,
            compression: true,
        }
    }
}

/// This machine as other devices will see it.
pub fn local_device(alias: Option<String>, device_type: DeviceType) -> DeviceInfo {
    let alias = alias
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .or_else(phone_model)
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok().map(|name| name.trim().to_owned()))
        .filter(|alias| !alias.is_empty())
        .unwrap_or_else(|| "FastFile device".into());
    DeviceInfo {
        // Other devices refuse names with control or bidi characters.
        alias: alias.chars().filter(|&c| !is_deceptive(c)).take(64).collect(),
        device_type,
        platform: std::env::consts::OS.into(),
        app_version: APP_VERSION.into(),
    }
}

/// The phone's marketing name ("Redmi Note 13 Pro"), or brand and model. Phones have no host
/// name, and this is what people call their phone.
#[cfg(target_os = "android")]
fn phone_model() -> Option<String> {
    let property = |name: &str| {
        let output = std::process::Command::new("getprop").arg(name).output().ok()?;
        let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        (!value.is_empty()).then_some(value)
    };
    if let Some(name) = property("ro.product.marketname").or_else(|| property("ro.product.vendor.marketname")) {
        return Some(name);
    }
    let model = property("ro.product.model")?;
    let Some(brand) = property("ro.product.brand") else { return Some(model) };
    if model.to_lowercase().starts_with(&brand.to_lowercase()) {
        return Some(model);
    }
    let mut letters = brand.chars();
    let brand: String = letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default();
    Some(format!("{brand} {model}"))
}

#[cfg(not(target_os = "android"))]
fn phone_model() -> Option<String> {
    None
}

/// An incoming transfer waiting for the user's decision.
#[derive(Debug, Clone)]
pub struct IncomingRequest {
    pub transfer: IncomingTransfer,
    /// Six-digit pairing code. Show it when `trusted` is false and ask the user to compare.
    pub sas: String,
    pub trusted: bool,
    pub remote_address: SocketAddr,
}

#[derive(Debug, Clone)]
pub enum Event {
    PeerFound(DiscoveredPeer),
    PeerUpdated(DiscoveredPeer),
    PeerLost(DiscoveredPeer),
    /// The text and photo previews of an offer: usually while its request is on screen.
    IncomingDetails {
        transfer_id: String,
        details: OfferDetails,
    },
    ReceiveProgress {
        peer: Fingerprint,
        transfer_id: String,
        progress: Progress,
    },
    ReceiveCompleted {
        peer: PeerIdentity,
        result: ReceiveResult,
    },
    /// A device scanned this device's QR code: both now trust each other.
    Paired {
        peer: PeerIdentity,
    },
    /// `transfer_id` is `None` when the connection failed before the offer arrived.
    ReceiveFailed {
        peer: Option<PeerIdentity>,
        transfer_id: Option<String>,
        error: String,
        kind: ErrorKind,
    },
}

#[derive(Debug, Clone)]
pub struct SendRequest {
    pub address: SocketAddr,
    /// Pin the receiver's identity, e.g. the fingerprint it announced.
    pub expected_fingerprint: Option<Fingerprint>,
    /// What to send; see [`FileSource::collect`] for files and folders on disk.
    pub files: Vec<FileSource>,
    /// A text message (a link, the clipboard) to send along, or alone with no files.
    pub text: Option<String>,
}

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
type IncomingHandler = Arc<dyn Fn(IncomingRequest) -> BoxFuture<Decision> + Send + Sync>;

#[derive(Clone)]
pub struct FastFile {
    inner: Arc<Inner>,
}

struct Inner {
    /// `device` and `download_directory` here are the initial values; see `settings`.
    config: FastFileConfig,
    settings: RwLock<Settings>,
    identity: Identity,
    key_location: KeyLocation,
    fingerprint: Fingerprint,
    on_incoming: IncomingHandler,
    events: mpsc::UnboundedSender<Event>,
    connections: Arc<std::sync::Mutex<Connections>>,
    shutdown: CancellationToken,
    discovery: Mutex<Option<LanDiscovery>>,
    port: Mutex<Option<u16>>,
    /// Cancellation of the transfers being received, by transfer id.
    receives: std::sync::Mutex<HashMap<String, CancellationToken>>,
    /// The QR code on screen, if any.
    invite: std::sync::Mutex<ActiveInvite>,
}

/// What an incoming connection turned out to be.
enum Incoming {
    Transfer(ReceiveResult),
    Paired,
}

/// What can change while the engine runs.
#[derive(Debug, Clone)]
struct Settings {
    device: DeviceInfo,
    download_directory: PathBuf,
}

impl std::fmt::Debug for FastFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FastFile")
            .field("fingerprint", &self.inner.fingerprint)
            .field("device", &self.device())
            .finish_non_exhaustive()
    }
}

impl FastFile {
    /// Loads (or creates) this device's identity. `on_incoming` decides on incoming transfers;
    /// accepting a device that is not yet trusted adds it to the trusted list.
    pub async fn new<H, Fut>(config: FastFileConfig, on_incoming: H) -> Result<(Self, mpsc::UnboundedReceiver<Event>)>
    where
        H: Fn(IncomingRequest) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Decision> + Send + 'static,
    {
        let (identity, key_location) = config.home.load_identity().await?;
        let (events, receiver) = mpsc::unbounded_channel();
        let settings =
            Settings { device: config.device.clone(), download_directory: config.download_directory.clone() };
        let inner = Inner {
            fingerprint: identity.fingerprint(),
            identity,
            key_location,
            settings: RwLock::new(settings),
            config,
            on_incoming: Arc::new(move |request| Box::pin(on_incoming(request))),
            events,
            connections: Arc::default(),
            shutdown: CancellationToken::new(),
            discovery: Mutex::new(None),
            port: Mutex::new(None),
            receives: std::sync::Mutex::new(HashMap::new()),
            invite: std::sync::Mutex::default(),
        };
        Ok((Self { inner: Arc::new(inner) }, receiver))
    }

    pub fn fingerprint(&self) -> &Fingerprint {
        &self.inner.fingerprint
    }

    pub fn device(&self) -> DeviceInfo {
        self.settings().device
    }

    /// Where the identity's private key is kept.
    pub fn key_location(&self) -> KeyLocation {
        self.inner.key_location
    }

    fn settings(&self) -> Settings {
        self.inner.settings.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Renames this device and/or moves the download folder. Transfers already running keep
    /// their folder; other devices see the new name at the next announcement (sent right away).
    pub async fn update(&self, alias: Option<String>, download_directory: Option<PathBuf>) -> Result<()> {
        {
            let mut settings = self.inner.settings.write().unwrap_or_else(PoisonError::into_inner);
            if let Some(alias) = alias {
                let alias: String = alias.trim().chars().filter(|&c| !is_deceptive(c)).take(64).collect();
                if !alias.is_empty() {
                    settings.device.alias = alias;
                }
            }
            if let Some(directory) = download_directory {
                settings.download_directory = directory;
            }
        }
        if self.inner.discovery.lock().await.is_some() {
            let port = *self.inner.port.lock().await;
            self.start_discovery(port).await?;
        }
        Ok(())
    }

    /// A one-time QR code invitation to pair with this device, valid for
    /// [`crate::pairing::INVITE_TTL`]. A new invitation replaces the previous one. Needs [`Self::start`].
    pub async fn invite(&self) -> Result<PairingInvite> {
        let port = (*self.inner.port.lock().await)
            .ok_or_else(|| Error::Cancelled("start receiving before showing a pairing code".into()))?;
        let addresses = ipv4_interfaces().into_iter().map(IpAddr::V4).collect();
        let invite = PairingInvite::new(addresses, port, self.inner.fingerprint.clone());
        self.lock_invite().set(invite.token.clone());
        Ok(invite)
    }

    /// Takes the QR code off screen: its token stops working.
    pub fn withdraw_invite(&self) {
        self.lock_invite().clear();
    }

    fn lock_invite(&self) -> std::sync::MutexGuard<'_, ActiveInvite> {
        self.inner.invite.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Pairs with the device whose QR code was scanned. Its fingerprint is pinned, so no
    /// pairing code needs comparing; afterwards both devices trust each other.
    pub async fn pair(&self, invite: &PairingInvite) -> Result<PeerIdentity> {
        let mut last_error = Error::Timeout("connecting");
        for address in invite.socket_addresses() {
            match tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(address)).await {
                Ok(Ok(stream)) => return self.pair_over(stream, invite).await,
                Ok(Err(error)) => last_error = error.into(),
                Err(_) => last_error = Error::Timeout("connecting"),
            }
        }
        Err(last_error)
    }

    async fn pair_over(&self, stream: TcpStream, invite: &PairingInvite) -> Result<PeerIdentity> {
        tune_socket(&stream);
        let (reader, writer) = stream.into_split();
        let device = self.device();
        let config = HandshakeConfig {
            role: Role::Initiator,
            identity: &self.inner.identity,
            device: &device,
            expected_fingerprint: Some(&invite.fingerprint),
        };
        let session = handshake(reader, writer, config).await?;
        let mut writer = session.writer;
        let mut inbox = session.reader.into_inbox();
        writer.send(&Message::Pair { token: invite.token.clone() }).await?;
        let answer = inbox.expect().await;
        writer.close().await;
        match answer? {
            Message::Paired {} => {
                self.inner.config.home.trust(&session.peer).await?;
                Ok(session.peer)
            }
            Message::Cancel { reason } => Err(Error::PeerCancelled { by: "receiver", reason }),
            other => Err(Error::violation(format!("unexpected {}", other.name()))),
        }
    }

    pub fn home(&self) -> &Home {
        &self.inner.config.home
    }

    /// Starts accepting transfers and announcing this device. Returns the TCP port.
    pub async fn start(&self) -> Result<u16> {
        let mut port_slot = self.inner.port.lock().await;
        if let Some(port) = *port_slot {
            return Ok(port);
        }
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, self.inner.config.port)).await?;
        let port = listener.local_addr()?.port();
        let this = self.clone();
        tokio::spawn(async move { this.accept_loop(listener).await });
        self.start_discovery(Some(port)).await?;
        *port_slot = Some(port);
        // Partial files of transfers that were never resumed.
        let downloads = self.download_directory();
        tokio::task::spawn_blocking(move || remove_stale_parts(&downloads, PARTIAL_FILE_MAX_AGE));
        Ok(port)
    }

    /// Looks for devices without accepting transfers (send-only use).
    pub async fn browse(&self) -> Result<()> {
        if self.inner.discovery.lock().await.is_none() {
            self.start_discovery(None).await?;
        }
        Ok(())
    }

    pub async fn peers(&self) -> Vec<DiscoveredPeer> {
        self.inner.discovery.lock().await.as_ref().map(LanDiscovery::peers).unwrap_or_default()
    }

    /// Download directory for accepted files.
    pub fn download_directory(&self) -> PathBuf {
        self.settings().download_directory
    }

    /// Stops a transfer being received (the sender is told why). Returns whether it was running.
    pub fn cancel_receive(&self, transfer_id: &str) -> bool {
        let token = self.lock_receives().remove(transfer_id);
        token.inspect(CancellationToken::cancel).is_some()
    }

    fn lock_receives(&self) -> std::sync::MutexGuard<'_, HashMap<String, CancellationToken>> {
        self.inner.receives.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub async fn stop(&self) {
        self.inner.shutdown.cancel();
        if let Some(discovery) = self.inner.discovery.lock().await.take() {
            discovery.stop().await;
        }
    }

    /// Connects, authenticates and sends files.
    ///
    /// `confirm_peer` is called when the receiver is not trusted yet: show the pairing code and
    /// ask the user whether it matches the receiver's screen.
    pub async fn send<C, Fut>(
        &self,
        request: SendRequest,
        confirm_peer: C,
        cancel: &CancellationToken,
        mut on_state: impl FnMut(SendState),
        on_progress: impl FnMut(Progress),
    ) -> Result<SendSummary>
    where
        C: FnOnce(PeerIdentity, String) -> Fut,
        Fut: Future<Output = bool>,
    {
        let files = request.files;
        let text = request.text.filter(|text| !text.is_empty());
        if files.is_empty() && text.is_none() {
            return Err(Error::Cancelled("there is nothing to send (empty folder?)".into()));
        }
        if text.as_ref().is_some_and(|text| text.len() > MAX_TEXT_BYTES) {
            return Err(Error::Cancelled(format!("the text is longer than {} KB", MAX_TEXT_BYTES / 1000)));
        }

        on_state(SendState::Connecting);
        let stream = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(request.address))
            .await
            .map_err(|_| Error::Timeout("connecting"))??;
        tune_socket(&stream);
        let (reader, writer) = stream.into_split();

        on_state(SendState::Handshake);
        let device = self.device();
        let config = HandshakeConfig {
            role: Role::Initiator,
            identity: &self.inner.identity,
            device: &device,
            expected_fingerprint: request.expected_fingerprint.as_ref(),
        };
        let session = handshake(reader, writer, config).await?;
        let mut writer = session.writer;
        let home = &self.inner.config.home;

        // A new device: the user compares the pairing code while the offer is shown on the other
        // screen (with the same code), and it is trusted once they confirm.
        let pairing = if home.is_trusted(&session.peer.fingerprint).await? {
            None
        } else {
            let peer = session.peer.clone();
            Some(async move { confirm_peer(peer.clone(), session.sas).await && home.trust(&peer).await.is_ok() })
        };

        let mut inbox = session.reader.into_inbox();
        let outgoing = Outgoing { files: &files, text: text.as_deref(), compression: self.inner.config.compression };
        let result = send_files(&mut inbox, &mut writer, outgoing, pairing, cancel, on_state, on_progress).await;
        writer.close().await;
        result
    }

    async fn start_discovery(&self, port: Option<u16>) -> Result<()> {
        let mut slot = self.inner.discovery.lock().await;
        if let Some(previous) = slot.take() {
            previous.stop().await;
        }
        let config = DiscoveryConfig {
            group: self.inner.config.multicast_group,
            discovery_port: self.inner.config.discovery_port,
            ..DiscoveryConfig::new(self.inner.fingerprint.clone(), self.device(), port)
        };
        let (sender, mut receiver) = mpsc::unbounded_channel();
        *slot = Some(LanDiscovery::start(config, sender)?);

        let events = self.inner.events.clone();
        tokio::spawn(async move {
            while let Some(event) = receiver.recv().await {
                let event = match event {
                    PeerEvent::Found(peer) => Event::PeerFound(peer),
                    PeerEvent::Updated(peer) => Event::PeerUpdated(peer),
                    PeerEvent::Lost(peer) => Event::PeerLost(peer),
                };
                let _ = events.send(event);
            }
        });
        Ok(())
    }

    async fn accept_loop(self, listener: TcpListener) {
        loop {
            tokio::select! {
                () = self.inner.shutdown.cancelled() => break,
                accepted = listener.accept() => {
                    let Ok((stream, address)) = accepted else { continue };
                    // Several transfers may run at once (the UI queues the questions); beyond the
                    // limits a connection is turned away before any work is done for it.
                    let Some(admission) = Connections::admit(&self.inner.connections, address.ip()) else {
                        drop(stream);
                        continue;
                    };
                    let this = self.clone();
                    tokio::spawn(async move {
                        this.handle_connection(stream, address).await;
                        drop(admission);
                    });
                }
            }
        }
    }

    async fn handle_connection(&self, stream: TcpStream, address: SocketAddr) {
        let mut peer = None;
        let transfer_id = Arc::new(OnceLock::new());
        let result = self.receive(stream, address, &mut peer, &transfer_id).await;
        let event = match result {
            Ok((peer, Incoming::Transfer(result))) => Event::ReceiveCompleted { peer, result },
            Ok((peer, Incoming::Paired)) => Event::Paired { peer },
            Err(error) => Event::ReceiveFailed {
                peer,
                transfer_id: transfer_id.get().cloned(),
                kind: error.kind(),
                error: error.to_string(),
            },
        };
        let _ = self.inner.events.send(event);
    }

    async fn receive(
        &self,
        stream: TcpStream,
        address: SocketAddr,
        peer_slot: &mut Option<PeerIdentity>,
        transfer_id: &Arc<OnceLock<String>>,
    ) -> Result<(PeerIdentity, Incoming)> {
        tune_socket(&stream);
        let (reader, writer) = stream.into_split();
        let settings = self.settings();
        let config = HandshakeConfig {
            role: Role::Responder,
            identity: &self.inner.identity,
            device: &settings.device,
            expected_fingerprint: None,
        };
        let session = handshake(reader, writer, config).await?;
        let peer = session.peer;
        *peer_slot = Some(peer.clone());
        let home = self.inner.config.home.clone();
        let mut inbox = session.reader.into_inbox();
        let mut writer = session.writer;

        // The sender's first message follows the handshake at once; a peer that stays silent must
        // not keep one of the few receive slots.
        let first = tokio::time::timeout(HANDSHAKE_TIMEOUT, inbox.expect())
            .await
            .map_err(|_| Error::Timeout("waiting for the offer"))??;
        let offer = match first {
            Message::Pair { token } => {
                let result = self.accept_pairing(&token, &peer, &mut writer).await;
                writer.close().await;
                return result.map(|()| (peer, Incoming::Paired));
            }
            offer => offer,
        };
        let trusted = home.is_trusted(&peer.fingerprint).await?;

        let handler = Arc::clone(&self.inner.on_incoming);
        let sas = session.sas;
        let cancel = self.inner.shutdown.child_token();
        let decide = |transfer: IncomingTransfer| {
            let peer = transfer.peer.clone();
            let _ = transfer_id.set(transfer.transfer_id.clone());
            self.lock_receives().insert(transfer.transfer_id.clone(), cancel.clone());
            let request = IncomingRequest { transfer, sas, trusted, remote_address: address };
            async move {
                let decision = handler(request).await;
                if decision == Decision::Accept && !trusted && home.trust(&peer).await.is_err() {
                    return Decision::Reject("could not save the trusted device".into());
                }
                decision
            }
        };

        let details_events = self.inner.events.clone();
        let details_id = Arc::clone(transfer_id);
        let on_details = move |details: &OfferDetails| {
            let transfer_id = details_id.get().cloned().unwrap_or_default();
            let _ = details_events.send(Event::IncomingDetails { transfer_id, details: details.clone() });
        };
        let events = self.inner.events.clone();
        let fingerprint = peer.fingerprint.clone();
        let progress_id = Arc::clone(transfer_id);
        let on_progress = move |progress| {
            let transfer_id = progress_id.get().cloned().unwrap_or_default();
            let _ = events.send(Event::ReceiveProgress { peer: fingerprint.clone(), transfer_id, progress });
        };
        let sinks = DirectorySinkFactory::new(&settings.download_directory);

        let result =
            receive_files(&mut inbox, &mut writer, &peer, offer, decide, on_details, &sinks, &cancel, on_progress)
                .await;
        if let Some(id) = transfer_id.get() {
            self.lock_receives().remove(id);
        }
        writer.close().await;
        if result.is_err() {
            // Give the sender time to read our CANCEL. Closing with its data still unread resets
            // the connection, and Windows then drops what we sent before the reset.
            let drain = async { while inbox.expect().await.is_ok() {} };
            let _ = tokio::time::timeout(CANCEL_LINGER, drain).await;
        }
        result.map(|result| (peer, Incoming::Transfer(result)))
    }

    async fn accept_pairing<W: tokio::io::AsyncWrite + Unpin>(
        &self,
        token: &str,
        peer: &PeerIdentity,
        writer: &mut ChannelWriter<W>,
    ) -> Result<()> {
        if !self.lock_invite().redeem(token) {
            let reason = "the QR code expired or was already used";
            writer.send(&Message::Cancel { reason: reason.into() }).await?;
            return Err(Error::AuthenticationFailed(reason.into()));
        }
        self.inner.config.home.trust(peer).await?;
        writer.send(&Message::Paired {}).await
    }
}

/// Incoming connections being handled, in total and per remote host.
///
/// Anyone on the network can connect, and a connection holds a slot until it ends (at most a
/// handshake timeout for a silent one). The per-host cap keeps a single machine from taking
/// all of them and blocking transfers from everyone else.
#[derive(Debug, Default)]
struct Connections {
    total: usize,
    per_host: HashMap<IpAddr, usize>,
}

impl Connections {
    fn admit(connections: &Arc<std::sync::Mutex<Self>>, host: IpAddr) -> Option<Admission> {
        let mut state = connections.lock().unwrap_or_else(PoisonError::into_inner);
        let from_host = state.per_host.get(&host).copied().unwrap_or(0);
        if state.total >= MAX_CONCURRENT_RECEIVES || from_host >= MAX_CONNECTIONS_PER_HOST {
            return None;
        }
        state.total += 1;
        state.per_host.insert(host, from_host + 1);
        Some(Admission { connections: Arc::clone(connections), host })
    }
}

/// A slot in [`Connections`], given back when dropped.
struct Admission {
    connections: Arc<std::sync::Mutex<Connections>>,
    host: IpAddr,
}

impl Drop for Admission {
    fn drop(&mut self) {
        let mut state = self.connections.lock().unwrap_or_else(PoisonError::into_inner);
        state.total -= 1;
        if let Some(count) = state.per_host.get_mut(&self.host) {
            *count -= 1;
            if *count == 0 {
                state.per_host.remove(&self.host);
            }
        }
    }
}

/// No Nagle delay, and TCP keepalive so a vanished peer is noticed.
fn tune_socket(stream: &TcpStream) {
    let _ = stream.set_nodelay(true);
    let keepalive = TcpKeepalive::new().with_time(Duration::from_secs(10)).with_interval(Duration::from_secs(5));
    let _ = SockRef::from(stream).set_tcp_keepalive(&keepalive);
}
