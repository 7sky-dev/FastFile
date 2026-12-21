use std::future::Future;
use std::time::Instant;

use sha2::Digest;
use tokio::io::AsyncWrite;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::{Decision, OfferDetails, ReceiveResult, TransferredFile};
use crate::channel::{ChannelWriter, Inbox};
use crate::compression;
use crate::constants::{MAX_UNCONFIRMED_FILES, PARALLEL_COMMITS};
use crate::crypto::Hasher;
use crate::error::{Error, Result};
use crate::files::{FileSink, SinkFactory, resume_key};
use crate::handshake::PeerIdentity;
use crate::messages::{FileMeta, Message, ResumePoint, reason};
use crate::previews;
use crate::progress::{Progress, ProgressTracker};

/// What the user is asked to accept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingTransfer {
    pub transfer_id: String,
    /// A text and/or photo previews will follow, see [`receive_files`]'s `on_details`. From a
    /// new device they arrive once its user has confirmed the pairing code.
    pub has_details: bool,
    pub files: Vec<FileMeta>,
    pub total_bytes: u64,
    /// Bytes already here from an earlier, interrupted transfer of the same files.
    pub resumable_bytes: u64,
    pub peer: PeerIdentity,
}

/// Receives one transfer, starting from its OFFER (already read by the caller). Everything the
/// sender says is checked: files arrive in the announced order, never exceed their announced
/// size, and are only committed once their SHA-256 matches.
///
/// `on_details` gets the offer's text and previews when they arrive: usually while the user is
/// still deciding, possibly after (they are then waited for before any file data).
///
/// Files kept from an interrupted transfer are resumed: ACCEPT tells the sender where to
/// continue, and the kept bytes are hashed again so the whole file is still verified.
#[allow(clippy::too_many_arguments)]
pub async fn receive_files<W, F, D, Fut>(
    inbox: &mut Inbox,
    writer: &mut ChannelWriter<W>,
    peer: &PeerIdentity,
    offer: Message,
    decide: D,
    on_details: impl FnMut(&OfferDetails),
    sinks: &F,
    cancel: &CancellationToken,
    on_progress: impl FnMut(Progress),
) -> Result<ReceiveResult>
where
    W: AsyncWrite + Unpin,
    F: SinkFactory,
    F::Sink: 'static,
    D: FnOnce(IncomingTransfer) -> Fut,
    Fut: Future<Output = Decision>,
{
    let result = run(inbox, writer, peer, offer, decide, on_details, sinks, cancel, on_progress).await;
    if let Err(error) = &result
        && !error.is_known_to_peer()
    {
        let _ = writer.send(&Message::Cancel { reason: reason(&error.to_string()) }).await;
    }
    result
}

#[allow(clippy::too_many_arguments)]
async fn run<W, F, D, Fut>(
    inbox: &mut Inbox,
    writer: &mut ChannelWriter<W>,
    peer: &PeerIdentity,
    offer: Message,
    decide: D,
    on_details: impl FnMut(&OfferDetails),
    sinks: &F,
    cancel: &CancellationToken,
    on_progress: impl FnMut(Progress),
) -> Result<ReceiveResult>
where
    W: AsyncWrite + Unpin,
    F: SinkFactory,
    F::Sink: 'static,
    D: FnOnce(IncomingTransfer) -> Fut,
    Fut: Future<Output = Decision>,
{
    let (transfer_id, files, offered_compression, has_details) = match offer {
        Message::Offer { transfer_id, files, compression, details } => (transfer_id, files, compression, details),
        other => return Err(unexpected(other)),
    };
    let total_bytes = files.iter().map(|file| file.size).sum();
    let resume_keys: Vec<Option<String>> = files.iter().map(|file| resume_key(&peer.fingerprint, file)).collect();
    let mut offsets = Vec::with_capacity(files.len());
    for (file, key) in files.iter().zip(&resume_keys) {
        offsets.push(match key {
            Some(key) => sinks.kept_bytes(file, key).await,
            None => 0,
        });
    }
    let resumable_bytes = offsets.iter().sum();
    let request = IncomingTransfer {
        transfer_id: transfer_id.clone(),
        has_details,
        files: files.clone(),
        total_bytes,
        resumable_bytes,
        peer: peer.clone(),
    };

    // While the user decides, keep listening: the details arrive, or the sender gives up.
    let mut details = Details { expected: has_details, received: None, notify: on_details };
    let decision = {
        let decide = decide(request);
        tokio::pin!(decide);
        loop {
            tokio::select! {
                decision = &mut decide => break decision,
                message = next(inbox, cancel) => details.take(message?, &transfer_id, &files)?,
            }
        }
    };
    if let Decision::Reject(why) = decision {
        writer.send(&Message::Reject { transfer_id: transfer_id.clone(), reason: reason(&why) }).await?;
        return Ok(ReceiveResult::Rejected { transfer_id });
    }
    let resume = files
        .iter()
        .zip(&offsets)
        .filter(|&(_, &offset)| offset > 0)
        .map(|(file, &offset)| ResumePoint { file_index: file.index, offset })
        .collect();
    let compression = offered_compression.into_iter().find(|name| name == compression::ZSTD);
    writer.send(&Message::Accept { transfer_id: transfer_id.clone(), resume, compression }).await?;
    if details.missing() {
        // A new device's user confirms the pairing code after our ACCEPT, then the details come.
        details.take(next(inbox, cancel).await?, &transfer_id, &files)?;
    }
    let text = details.received.and_then(|details| details.text);

    let started = Instant::now();
    let mut progress = ProgressTracker::new(total_bytes, on_progress);
    let mut outbox = Outbox { writer, committer: Committer::start(), received: Vec::with_capacity(files.len()) };
    for ((file, key), &offset) in files.iter().zip(&resume_keys).zip(&offsets) {
        // Nothing is created on disk until the sender actually starts the file: a sender whose
        // user does not confirm the pairing code cancels right after our ACCEPT.
        let first = outbox.next(inbox, cancel).await?;
        if !matches!(first, Message::Data { .. } | Message::FileEnd { .. }) {
            return Err(unexpected(first));
        }
        let (mut sink, hasher) = sinks.create(file, key.as_deref(), offset).await?;
        progress.skip(offset);
        progress.start_file(file.index, &file.name);
        match receive_file(inbox, &mut outbox, first, file, offset, hasher, &mut sink, cancel, &mut progress).await {
            Ok(sha256) => outbox.committer.submit(file, sha256, sink).await?,
            Err(error) => {
                if keeps_partial_file(&error) {
                    sink.keep().await;
                } else {
                    sink.abort().await;
                }
                if matches!(error, Error::IntegrityCheckFailed(_)) {
                    outbox
                        .writer
                        .send(&Message::FileResult {
                            file_index: file.index,
                            ok: false,
                            error: Some("SHA-256 mismatch".into()),
                        })
                        .await?;
                }
                return Err(error);
            }
        }
    }
    let received = outbox.finish().await?;

    progress.finish();
    Ok(ReceiveResult::Completed {
        transfer_id,
        text,
        files: received,
        total_bytes,
        resumed_bytes: resumable_bytes,
        duration_secs: started.elapsed().as_secs_f64(),
    })
}

/// Our side of the connection during a transfer: FILE_RESULTs go out as files reach the disk,
/// also while we wait for the sender's next message (it may be waiting for them).
struct Outbox<'w, W, S> {
    writer: &'w mut ChannelWriter<W>,
    committer: Committer<S>,
    received: Vec<TransferredFile>,
}

impl<W: AsyncWrite + Unpin, S: FileSink + 'static> Outbox<'_, W, S> {
    /// The sender's next message, confirming committed files meanwhile.
    async fn next(&mut self, inbox: &mut Inbox, cancel: &CancellationToken) -> Result<Message> {
        loop {
            tokio::select! {
                () = cancel.cancelled() => return Err(Error::Cancelled("stopped by the receiver".into())),
                message = inbox.expect() => return message,
                Some(done) = self.committer.finished(), if self.committer.pending > 0 => self.confirm(done?).await?,
            }
        }
    }

    /// Waits for the last files to reach the disk and confirms them.
    async fn finish(mut self) -> Result<Vec<TransferredFile>> {
        self.committer.close();
        while self.committer.pending > 0 {
            let Some(done) = self.committer.finished().await else { break };
            self.confirm(done?).await?;
        }
        Ok(self.received)
    }

    async fn confirm(&mut self, file: TransferredFile) -> Result<()> {
        // Files are numbered 0..n-1 in the order they arrive (checked when the offer is read),
        // and they are committed in that order.
        let file_index = self.received.len() as u32;
        self.writer.send(&Message::FileResult { file_index, ok: true, error: None }).await?;
        self.received.push(file);
        Ok(())
    }
}

/// Finishes verified files (flush, fsync, rename into place) on its own task, in order, while
/// the next file is already arriving. With many small files the disk work would otherwise
/// stall the connection once per file.
struct Committer<S> {
    queue: Option<mpsc::Sender<(TransferredFile, S)>>,
    finished: mpsc::UnboundedReceiver<Result<TransferredFile>>,
    pending: usize,
}

impl<S: FileSink + 'static> Committer<S> {
    fn start() -> Self {
        let (queue, mut work) = mpsc::channel::<(TransferredFile, S)>(MAX_UNCONFIRMED_FILES);
        let (done, finished) = mpsc::unbounded_channel();
        // Not cancelled with the transfer: files in the queue are verified and worth keeping.
        tokio::spawn(async move {
            // A few files are finished at once (each fsync waits for the disk on its own),
            // and reported in the order they arrived.
            let mut running = std::collections::VecDeque::new();
            let mut open = true;
            while open || !running.is_empty() {
                tokio::select! {
                    job = work.recv(), if open && running.len() < PARALLEL_COMMITS => match job {
                        Some((mut file, sink)) => running.push_back(tokio::spawn(async move {
                            let path = sink.commit().await?;
                            file.path = Some(path);
                            Ok(file)
                        })),
                        None => open = false,
                    },
                    result = async { running.front_mut().expect("guarded by the condition").await }, if !running.is_empty() => {
                        running.pop_front();
                        let result = result.unwrap_or_else(|error| Err(Error::Io(std::io::Error::other(error))));
                        if done.send(result).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        Self { queue: Some(queue), finished, pending: 0 }
    }

    async fn submit(&mut self, meta: &FileMeta, sha256: String, sink: S) -> Result<()> {
        let file = TransferredFile { name: meta.name.clone(), size: meta.size, sha256, path: None };
        let queue = self.queue.as_ref().expect("no files after close()");
        queue.send((file, sink)).await.map_err(|_| Error::Io(std::io::Error::other("the file writer stopped")))?;
        self.pending += 1;
        Ok(())
    }

    /// No more files: lets the writer task end once the queue is done.
    fn close(&mut self) {
        self.queue = None;
    }

    /// The next committed file, in order. Cancel-safe.
    async fn finished(&mut self) -> Option<Result<TransferredFile>> {
        let result = self.finished.recv().await;
        if result.is_some() {
            self.pending -= 1;
        }
        result
    }
}

/// Whether an interrupted file is worth keeping for a later resume. Not when its content is
/// suspect, and not when the user here cancelled: they do not want it.
fn keeps_partial_file(error: &Error) -> bool {
    !matches!(
        error,
        Error::IntegrityCheckFailed(_) | Error::ProtocolViolation(_) | Error::DecryptionFailed | Error::Cancelled(_)
    )
}

/// Streams one file, starting with its `first` message, into `sink` after the `offset` bytes
/// already there (and in `hasher`), and verifies it. Returns its SHA-256 (hex) on success.
#[allow(clippy::too_many_arguments)]
async fn receive_file<W: AsyncWrite + Unpin, S: FileSink + 'static, P: FnMut(Progress)>(
    inbox: &mut Inbox,
    outbox: &mut Outbox<'_, W, S>,
    first: Message,
    file: &FileMeta,
    offset: u64,
    mut hasher: Hasher,
    sink: &mut S,
    cancel: &CancellationToken,
    progress: &mut ProgressTracker<P>,
) -> Result<String> {
    let mut received = offset;
    let mut next = Some(first);
    loop {
        let message = match next.take() {
            Some(message) => message,
            None => outbox.next(inbox, cancel).await?,
        };
        match message {
            Message::Data { file_index, chunk } => {
                if file_index != file.index {
                    return Err(Error::violation("DATA for an unexpected file"));
                }
                received += chunk.len() as u64;
                if received > file.size {
                    return Err(Error::violation(format!("{} is larger than announced", file.name)));
                }
                hasher.update(&chunk);
                sink.write(&chunk).await?;
                progress.add(chunk.len() as u64);
            }
            Message::FileEnd { file_index, sha256 } => {
                if file_index != file.index || received != file.size {
                    return Err(Error::violation(format!("{} ended early or out of order", file.name)));
                }
                let actual = hasher.finalize();
                let expected = hex::decode(&sha256).map_err(|_| Error::violation("bad sha256"))?;
                // Constant-time comparison is not needed for a public hash, but costs nothing.
                if !constant_time_eq(&actual, &expected) {
                    return Err(Error::IntegrityCheckFailed(file.name.clone()));
                }
                return Ok(sha256);
            }
            other => return Err(unexpected(other)),
        }
    }
}

async fn next(inbox: &mut Inbox, cancel: &CancellationToken) -> Result<Message> {
    tokio::select! {
        () = cancel.cancelled() => Err(Error::Cancelled("stopped by the receiver".into())),
        message = inbox.expect() => message,
    }
}

/// The DETAILS an offer announced: they come once, before any file data.
struct Details<N> {
    expected: bool,
    received: Option<OfferDetails>,
    notify: N,
}

impl<N: FnMut(&OfferDetails)> Details<N> {
    fn missing(&self) -> bool {
        self.expected && self.received.is_none()
    }

    /// Takes the sender's next message, which can only be the expected DETAILS (or CANCEL).
    fn take(&mut self, message: Message, transfer_id: &str, files: &[FileMeta]) -> Result<()> {
        match message {
            Message::Details { transfer_id: id, text, previews } if self.missing() && id == transfer_id => {
                // A preview shows what a file is, so only photos may have one: a pretty picture on
                // "invoice.exe" would be a lie.
                let is_offered_photo =
                    |index: u32| files.get(index as usize).is_some_and(|file| previews::is_photo(&file.name));
                if !previews.iter().all(|preview| is_offered_photo(preview.file_index)) {
                    return Err(Error::violation("preview of a file that is not an offered photo"));
                }
                let details = OfferDetails { text, previews };
                (self.notify)(&details);
                self.received = Some(details);
                Ok(())
            }
            other => Err(unexpected(other)),
        }
    }
}

fn unexpected(message: Message) -> Error {
    match message {
        Message::Cancel { reason } => Error::PeerCancelled { by: "sender", reason },
        other => Error::violation(format!("unexpected {}", other.name())),
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}
