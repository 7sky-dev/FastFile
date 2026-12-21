use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, bail};
use console::style;
use fastfile_core::discovery::DiscoveredPeer;
use fastfile_core::files::FileSource;
use fastfile_core::handshake::PeerIdentity;
use fastfile_core::home::Home;
use fastfile_core::messages::DeviceType;
use fastfile_core::pairing::PairingInvite;
use fastfile_core::service::local_device;
use fastfile_core::{
    Decision, Event, FastFile, FastFileConfig, IncomingRequest, ReceiveResult, SendRequest, SendState,
};
use tokio_util::sync::CancellationToken;

use crate::ui;

#[derive(Debug)]
pub struct Options {
    pub alias: Option<String>,
    pub home: Option<PathBuf>,
}

impl Options {
    fn config(&self, download_directory: Option<PathBuf>) -> FastFileConfig {
        let downloads = download_directory.unwrap_or_else(fastfile_core::home::default_download_directory);
        FastFileConfig {
            // The default home is shared with the desktop app, which keeps the key in the keychain.
            home: self.home.clone().map_or_else(fastfile_core::keychain::Keychain::default_home, Home::new),
            ..FastFileConfig::new(local_device(self.alias.clone(), DeviceType::Desktop), downloads)
        }
    }

    /// An engine that only sends: incoming transfers are refused.
    async fn engine(&self) -> anyhow::Result<FastFile> {
        let (engine, _) =
            FastFile::new(self.config(None), |_| async { Decision::Reject("this device is not receiving".into()) })
                .await?;
        Ok(engine)
    }
}

/// Shows an incoming transfer and asks whether to accept it.
async fn ask(request: IncomingRequest, auto_accept: bool) -> Decision {
    let peer = &request.transfer.peer;
    println!();
    ui::info(format!(
        "{} {} wants to send you:",
        style(&peer.device.alias).bold(),
        style(format!("({})", request.remote_address)).dim()
    ));
    if request.transfer.has_details && request.transfer.files.is_empty() {
        println!("    {}", style("A text message (shown when it arrives)").dim());
    }
    for file in &request.transfer.files {
        println!("    {} {}", file.name, style(ui::bytes(file.size)).dim());
    }
    if request.transfer.files.len() > 1 {
        println!("    {}", style(format!("{} in total", ui::bytes(request.transfer.total_bytes))).dim());
    }
    if request.transfer.resumable_bytes > 0 {
        println!(
            "    {}",
            style(format!(
                "{} already here from an interrupted transfer, it will resume",
                ui::bytes(request.transfer.resumable_bytes)
            ))
            .cyan()
        );
    }
    let question = if request.trusted {
        println!("  🔒 {} {}", style("Trusted device").green(), style(peer.fingerprint.short()).dim());
        if auto_accept {
            return Decision::Accept;
        }
        "Accept?"
    } else {
        println!("  {} Check that the sender shows the same code:", style("New device.").yellow());
        ui::pairing_code(&request.sas);
        "Codes match, accept?"
    };
    if ui::confirm(question.into()).await { Decision::Accept } else { Decision::Reject("declined by the user".into()) }
}

pub async fn receive(options: Options, dir: Option<PathBuf>, auto_accept: bool, qr: bool) -> anyhow::Result<()> {
    let (engine, mut events) = FastFile::new(options.config(dir), move |request| ask(request, auto_accept)).await?;

    let port = engine.start().await?;
    println!("{} is ready to receive as {}", style("FastFile").bold(), style(&engine.device().alias).bold());
    println!("{}", style(format!("  Fingerprint {} · TCP port {port}", engine.fingerprint().short())).dim());
    if qr {
        let invite = engine.invite().await?;
        println!();
        println!("  Scan with FastFile on your phone to pair (valid for 10 minutes, once):");
        println!("{}", ui::qr_code(&invite.to_link()));
        println!("{}", style(format!("  {}", invite.to_link())).dim());
    }
    print_waiting();

    let mut bar = None;
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            Some(event) = events.recv() => match event {
                Event::ReceiveProgress { progress, .. } => ui::follow(&mut bar, &progress),
                // Arrives while the question is on screen (from a new device: once its user
                // has confirmed the code). Photo previews have no use in a terminal.
                Event::IncomingDetails { details, .. } => {
                    if let Some(text) = details.text {
                        println!("    {} {}", style("Text:").bold(), ui::preview(&text));
                    }
                }
                Event::ReceiveCompleted { result: ReceiveResult::Completed { text, files, total_bytes, resumed_bytes, duration_secs, .. }, .. } => {
                    if let Some(bar) = bar.take() { bar.finish_and_clear(); }
                    if let Some(text) = text {
                        ui::ok("Text received:");
                        println!("{text}");
                    }
                    if files.is_empty() {
                        print_waiting();
                        continue;
                    }
                    for file in files {
                        let path = file.path.map(|p| p.display().to_string()).unwrap_or_default();
                        ui::ok(format!("{path} {}", style(format!("sha256 {}…", &file.sha256[..16])).dim()));
                    }
                    println!("{}", style(format!("  {} in {}{}, integrity verified", ui::bytes(total_bytes), ui::duration(duration_secs), resumed_note(resumed_bytes))).dim());
                    print_waiting();
                }
                Event::ReceiveCompleted { peer, result: ReceiveResult::Rejected { .. } } => {
                    println!("{} Declined the transfer from {}", style("✖").red(), peer.device.alias);
                    print_waiting();
                }
                Event::ReceiveFailed { error, .. } => {
                    if let Some(bar) = bar.take() { bar.abandon(); }
                    ui::print_error(&anyhow::anyhow!(error));
                    print_waiting();
                }
                Event::Paired { peer } => {
                    ui::ok(format!("Paired with {} {}", style(&peer.device.alias).bold(), style(peer.fingerprint.short()).dim()));
                    print_waiting();
                }
                Event::PeerFound(_) | Event::PeerUpdated(_) | Event::PeerLost(_) => {}
            },
        }
    }
    println!("{}", style("\nStopping…").dim());
    engine.stop().await;
    Ok(())
}

fn print_waiting() {
    println!("{}", style("  Waiting for transfers. Press Ctrl+C to stop.").dim());
}

pub async fn send(
    options: Options,
    files: Vec<PathBuf>,
    text: Option<String>,
    to: Option<String>,
) -> anyhow::Result<()> {
    let text = match text.as_deref() {
        Some("-") => Some(std::io::read_to_string(std::io::stdin())?),
        _ => text,
    };
    anyhow::ensure!(!files.is_empty() || text.is_some(), "give files to send, --text, or both");
    let engine = options.engine().await?;
    let (address, expected_fingerprint) = resolve_target(&engine, to.as_deref()).await?;

    let cancel = CancellationToken::new();
    let on_ctrl_c = cancel.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            on_ctrl_c.cancel();
        }
    });

    let mut bar = None;
    let confirm = |peer: PeerIdentity, sas: String| async move {
        println!(
            "  {} {} {}",
            style("New device:").yellow(),
            style(&peer.device.alias).bold(),
            style(peer.fingerprint.short()).dim()
        );
        println!("  Make sure the receiver shows the same code:");
        ui::pairing_code(&sas);
        ui::confirm("Codes match?".into()).await
    };
    let on_state = |state| match state {
        SendState::Connecting => ui::wait(format!("Connecting to {address}")),
        SendState::AwaitingDecision => ui::wait("Waiting for the receiver to accept…"),
        SendState::Transferring => println!("🔒 Sending, end-to-end encrypted"),
        SendState::Handshake | SendState::Completed => {}
    };
    let result = engine
        .send(
            SendRequest { address, expected_fingerprint, files: FileSource::collect(&files).await?, text },
            confirm,
            &cancel,
            on_state,
            |progress| {
                ui::follow(&mut bar, &progress);
            },
        )
        .await;
    if let Some(bar) = bar {
        bar.finish_and_clear();
    }
    engine.stop().await;

    let summary = result?;
    #[allow(clippy::cast_precision_loss, clippy::cast_sign_loss)] // Non-negative, far below 2^52.
    let speed = ((summary.total_bytes - summary.resumed_bytes) as f64 / summary.duration_secs.max(0.001)) as u64;
    if summary.files.is_empty() {
        ui::ok("Sent the text");
        return Ok(());
    }
    ui::ok(format!(
        "Sent {} file(s), {} in {}{} {}",
        summary.files.len(),
        ui::bytes(summary.total_bytes),
        ui::duration(summary.duration_secs),
        resumed_note(summary.resumed_bytes),
        style(format!("({}/s, SHA-256 verified by the receiver)", ui::bytes(speed))).dim()
    ));
    Ok(())
}

pub async fn pair(options: Options, link: &str) -> anyhow::Result<()> {
    let invite = PairingInvite::parse(link).ok_or_else(|| anyhow::anyhow!("this is not a FastFile pairing link"))?;
    let engine = options.engine().await?;
    ui::wait(format!("Pairing with {}", invite.fingerprint.short()));
    let peer = engine.pair(&invite).await?;
    ui::ok(format!("Paired with {} {}", style(&peer.device.alias).bold(), style(peer.fingerprint.short()).dim()));
    Ok(())
}

fn resumed_note(resumed_bytes: u64) -> String {
    if resumed_bytes == 0 {
        String::new()
    } else {
        format!(", resumed: {} were already there", ui::bytes(resumed_bytes))
    }
}

/// `--to` accepts `host:port`, a device name or a fingerprint prefix; without it, the user picks.
/// For discovered devices the announced fingerprint is pinned: if someone else answers, the
/// handshake fails.
async fn resolve_target(
    engine: &FastFile,
    to: Option<&str>,
) -> anyhow::Result<(SocketAddr, Option<fastfile_core::Fingerprint>)> {
    if let Some(target) = to.filter(|t| t.contains(':')) {
        let address =
            tokio::net::lookup_host(target).await?.next().with_context(|| format!("cannot resolve {target}"))?;
        return Ok((address, None));
    }

    engine.browse().await?;
    ui::wait("Looking for devices on the local network…");
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    let peers = engine.peers().await;

    let chosen: DiscoveredPeer = if let Some(needle) = to {
        let needle = needle.to_lowercase();
        let prefix = needle.replace(' ', "");
        let mut matches = peers.into_iter().filter(|peer| {
            peer.device.alias.to_lowercase() == needle || peer.fingerprint.as_str().starts_with(&prefix)
        });
        match (matches.next(), matches.next()) {
            (Some(peer), None) => peer,
            (None, _) => bail!("no device matches \"{needle}\""),
            (Some(_), Some(_)) => bail!("\"{needle}\" matches several devices"),
        }
    } else {
        if peers.is_empty() {
            bail!("no devices found. Is `fastfile receive` running on the other device, on the same network?");
        }
        let labels = peers
            .iter()
            .map(|peer| {
                format!(
                    "{} ({} · {} · {})",
                    peer.device.alias,
                    peer.address,
                    peer.device.platform,
                    peer.fingerprint.short()
                )
            })
            .collect();
        let index = if peers.len() == 1 {
            0
        } else {
            ui::select("Send to which device?".into(), labels).await.context("no device selected")?
        };
        peers.into_iter().nth(index).context("no device selected")?
    };
    Ok((SocketAddr::new(chosen.address, chosen.port), Some(chosen.fingerprint)))
}

pub async fn devices(options: Options, seconds: u64) -> anyhow::Result<()> {
    let engine = options.engine().await?;
    engine.browse().await?;
    ui::wait(format!("Scanning for {seconds} s…"));
    tokio::time::sleep(Duration::from_secs(seconds)).await;
    let peers = engine.peers().await;
    let trusted: Vec<_> = engine.home().trusted_devices().await?.into_iter().map(|(fp, _)| fp).collect();
    if peers.is_empty() {
        println!("  No devices found.");
    }
    for peer in peers {
        let lock = if trusted.contains(&peer.fingerprint) { " 🔒" } else { "" };
        println!(
            "  {}{lock} {}",
            style(&peer.device.alias).bold(),
            style(format!(
                "{}:{} · {:?} · {}",
                peer.address,
                peer.port,
                peer.device.device_type,
                peer.fingerprint.short()
            ))
            .dim()
        );
    }
    engine.stop().await;
    Ok(())
}

pub async fn trust_list(options: Options) -> anyhow::Result<()> {
    let devices = options.config(None).home.trusted_devices().await?;
    if devices.is_empty() {
        println!("  No trusted devices yet. A device is added once you confirm its pairing code.");
    }
    for (fingerprint, device) in devices {
        println!(
            "  🔒 {} {}",
            style(device.alias).bold(),
            style(format!("{} · since {}", fingerprint.short(), &device.added_at[..10])).dim()
        );
    }
    Ok(())
}

pub async fn trust_remove(options: Options, fingerprint: &str) -> anyhow::Result<()> {
    if options.config(None).home.untrust(fingerprint).await? {
        ui::ok("Removed");
        Ok(())
    } else {
        bail!("no single trusted device matches \"{fingerprint}\"")
    }
}

pub async fn whoami(options: Options) -> anyhow::Result<()> {
    let engine = options.engine().await?;
    println!("{} {}", style(&engine.device().alias).bold(), style(format!("({})", engine.device().platform)).dim());
    println!("  Fingerprint {}", engine.fingerprint().short());
    println!("{}", style(format!("  {}", engine.fingerprint())).dim());
    println!("{}", style(format!("  State in {}", engine.home().directory().display())).dim());
    Ok(())
}
