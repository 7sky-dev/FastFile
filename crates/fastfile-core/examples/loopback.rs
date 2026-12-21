//! Measures end-to-end throughput: two engines in one process, real TCP over loopback,
//! full handshake, encryption, hashing and disk writes.
//!
//! ```sh
//! cargo run --release --example loopback -- path/to/big-file-or-folder
//! cargo run --release --example loopback -- path/to/folder 3        # 3 ms of round-trip time
//! cargo run --release --example loopback -- path/to/folder 3 300    # ...and 300 Mbit/s
//! ```
//!
//! The optional arguments put a line between the two that delays every byte (half the round
//! trip each way) and, if given, limits the bandwidth: roughly what Wi-Fi does.
//! Set `FASTFILE_NO_COMPRESSION=1` to measure without compression.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use fastfile_core::files::FileSource;
use fastfile_core::home::Home;
use fastfile_core::messages::DeviceType;
use fastfile_core::service::local_device;
use fastfile_core::{Decision, Event, FastFile, FastFileConfig, SendRequest};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = PathBuf::from(args.next().ok_or("usage: loopback <file or folder> [round trip ms] [Mbit/s]")?);
    let round_trip = Duration::from_secs_f64(args.next().map_or(Ok(0.0), |ms| ms.parse::<f64>())? / 1000.0);
    let link = Link {
        one_way: round_trip / 2,
        bytes_per_second: args.next().map(|mbit| mbit.parse::<f64>().map(|mbit| mbit * 1e6 / 8.0)).transpose()?,
    };

    let workspace = tempfile::tempdir()?;
    let config = |name: &str| FastFileConfig {
        home: Home::new(workspace.path().join(name)),
        discovery_port: 45_555,
        compression: std::env::var_os("FASTFILE_NO_COMPRESSION").is_none(),
        ..FastFileConfig::new(local_device(Some(name.into()), DeviceType::Desktop), workspace.path().join("received"))
    };
    let (receiver, mut events) = FastFile::new(config("receiver"), |_| async { Decision::Accept }).await?;
    let (sender, _) = FastFile::new(config("sender"), |_| async { Decision::Accept }).await?;
    let port = receiver.start().await?;
    let mut address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    if !round_trip.is_zero() || link.bytes_per_second.is_some() {
        address = slow_line(address, link).await?;
    }

    let files = FileSource::collect(&[path]).await?;
    let count = files.len();
    let request = SendRequest { address, expected_fingerprint: None, files, text: None };
    let summary = sender.send(request, |_, _| async { true }, &CancellationToken::new(), |_| {}, |_| {}).await?;
    while let Some(event) = events.recv().await {
        if matches!(event, Event::ReceiveCompleted { .. } | Event::ReceiveFailed { .. }) {
            break;
        }
    }

    #[allow(clippy::cast_precision_loss)]
    let (mib, files) = (summary.total_bytes as f64 / (1024.0 * 1024.0), count as f64);
    let seconds = summary.duration_secs;
    println!(
        "{count} file(s), {mib:.0} MiB in {seconds:.2} s = {:.0} MiB/s, {:.0} files/s (round trip {} ms{})",
        mib / seconds,
        files / seconds,
        round_trip.as_millis(),
        link.bytes_per_second.map_or(String::new(), |rate| format!(", {:.0} Mbit/s", rate * 8.0 / 1e6)),
    );
    receiver.stop().await;
    Ok(())
}

#[derive(Clone, Copy)]
struct Link {
    one_way: Duration,
    bytes_per_second: Option<f64>,
}

/// A TCP proxy in front of `target` that behaves like `link` in both directions.
async fn slow_line(target: SocketAddr, link: Link) -> std::io::Result<SocketAddr> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = listener.local_addr()?;
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let Ok(server) = TcpStream::connect(target).await else { continue };
            let _ = client.set_nodelay(true);
            let _ = server.set_nodelay(true);
            let (client_read, client_write) = client.into_split();
            let (server_read, server_write) = server.into_split();
            tokio::spawn(forward(client_read, server_write, link));
            tokio::spawn(forward(server_read, client_write, link));
        }
    });
    Ok(address)
}

async fn forward(mut from: impl AsyncReadExt + Unpin + Send + 'static, mut to: impl AsyncWriteExt + Unpin, link: Link) {
    // Bounded, so a slow link pushes back on the sender like a real one.
    let (queue, mut arrivals) = tokio::sync::mpsc::channel::<(Instant, Vec<u8>)>(64);
    tokio::spawn(async move {
        let mut buffer = vec![0u8; 64 * 1024];
        while let Ok(read) = from.read(&mut buffer).await {
            if read == 0 || queue.send((Instant::now() + link.one_way, buffer[..read].to_vec())).await.is_err() {
                break;
            }
        }
    });
    let mut free_at = Instant::now();
    while let Some((due, bytes)) = arrivals.recv().await {
        if let Some(rate) = link.bytes_per_second {
            #[allow(clippy::cast_precision_loss)]
            let on_the_wire = Duration::from_secs_f64(bytes.len() as f64 / rate);
            free_at = free_at.max(due - link.one_way) + on_the_wire;
            tokio::time::sleep_until(free_at + link.one_way).await;
        } else {
            tokio::time::sleep_until(due).await;
        }
        if to.write_all(&bytes).await.is_err() {
            break;
        }
    }
    let _ = to.shutdown().await;
}
