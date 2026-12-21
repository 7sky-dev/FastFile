use std::collections::VecDeque;
use std::time::{Duration, Instant};

use sha2::Digest;
use tokio::io::{AsyncReadExt, AsyncWrite};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::{Outgoing, SendState, SendSummary, TransferredFile};
use crate::channel::{ChannelWriter, Inbox};
use crate::compression::{self, Heuristics};
use crate::constants::{CHUNK_SIZE, DECISION_TIMEOUT, MAX_FRAME_SIZE, MAX_UNCONFIRMED_FILES, READ_AHEAD_CHUNKS};
use crate::crypto::{Hasher, TAG_LENGTH, random_bytes};
use crate::error::{Error, Result};
use crate::files::{FileSource, hash_prefix};
use crate::messages::{FileMeta, Message, ResumePoint, neutralize, reason};
use crate::previews;
use crate::progress::{Progress, ProgressTracker};

/// Chunks compressed at the same time, at most (each on a blocking thread).
const MAX_PARALLEL_COMPRESSION: usize = 4;

/// Sends a text and/or files over an authenticated channel.
///
/// `pairing` is the local user comparing the pairing code, when the receiver is new. It runs
/// while the offer is already on the other screen (which is where the code to compare with is
/// shown). Until it says yes, the receiver has only the file names and sizes: the text and the
/// photo previews (DETAILS) and all file data wait for it.
///
/// Each file is read exactly once: the SHA-256 is computed while streaming and sent at the end.
/// The receiver's messages are watched between chunks, so a CANCEL stops us immediately.
/// With `compression`, zstd is offered and, if accepted, used for the chunks that shrink.
pub async fn send_files<W: AsyncWrite + Unpin>(
    inbox: &mut Inbox,
    writer: &mut ChannelWriter<W>,
    outgoing: Outgoing<'_>,
    pairing: Option<impl Future<Output = bool>>,
    cancel: &CancellationToken,
    on_state: impl FnMut(SendState),
    on_progress: impl FnMut(Progress),
) -> Result<SendSummary> {
    let result = run(inbox, writer, outgoing, pairing, cancel, on_state, on_progress).await;
    if let Err(error) = &result {
        // Tell the receiver why we stopped, unless it already knows.
        if !error.is_known_to_peer() {
            let _ = writer.send(&Message::Cancel { reason: reason(&error.to_string()) }).await;
        }
    }
    result
}

async fn run<W: AsyncWrite + Unpin>(
    inbox: &mut Inbox,
    writer: &mut ChannelWriter<W>,
    outgoing: Outgoing<'_>,
    pairing: Option<impl Future<Output = bool>>,
    cancel: &CancellationToken,
    mut on_state: impl FnMut(SendState),
    on_progress: impl FnMut(Progress),
) -> Result<SendSummary> {
    let Outgoing { files, text, compression: offer_compression } = outgoing;
    let started = Instant::now();
    let transfer_id = hex::encode(random_bytes::<16>());
    let metas = files
        .iter()
        .enumerate()
        .map(|(index, file)| FileMeta {
            index: index as u32,
            // The receiver refuses names that could disguise a file; ours can only be odd, not hostile.
            name: neutralize(&file.name),
            size: file.size,
            mime_type: None,
            modified: file.modified,
        })
        .collect();
    let compression = if offer_compression { vec![compression::ZSTD.to_owned()] } else { Vec::new() };
    let details = text.is_some() || files.iter().any(|file| previews::is_photo(&file.name));
    writer.send(&Message::Offer { transfer_id: transfer_id.clone(), files: metas, compression, details }).await?;
    on_state(SendState::AwaitingDecision);

    let details = details.then(|| DetailsJob::start(transfer_id.clone(), text.map(str::to_owned), files));
    let accepted = go_ahead(inbox, writer, &transfer_id, pairing, details, cancel).await?;
    let offsets = resume_offsets(files, &accepted.resume)?;
    let compress = match accepted.compression.as_deref() {
        None => false,
        Some(compression::ZSTD) if offer_compression => true,
        Some(other) => return Err(Error::violation(format!("{other} compression was not offered"))),
    };
    let resumed_bytes = offsets.iter().sum();

    on_state(SendState::Transferring);
    let total_bytes = files.iter().map(|file| file.size).sum();
    let mut progress = ProgressTracker::new(total_bytes, on_progress);
    let mut sent_files = Vec::with_capacity(files.len());
    // The disk is read (and hashed) ahead on another task while we encrypt and send.
    let mut reader = ReadAhead::start(files.to_vec(), offsets.clone(), compress);
    // Files sent but not yet confirmed by the receiver. Waiting for each confirmation before
    // the next file would cost a network round trip per file, which dominates for small files.
    let mut unconfirmed = Unconfirmed::default();

    for (index, (source, &offset)) in files.iter().zip(&offsets).enumerate() {
        let index = index as u32;
        progress.skip(offset);
        progress.start_file(index, &source.name);
        let sha256 = loop {
            if let Some(message) = inbox.try_next() {
                unconfirmed.confirm(message?, files)?;
            }
            let read = tokio::select! {
                () = cancel.cancelled() => return Err(cancelled()),
                read = reader.next() => read?,
            };
            match read {
                Read::Chunk { bytes, compressed, len } => {
                    let sent = if compressed {
                        writer.send_compressed_data(index, &bytes).await
                    } else {
                        writer.send_data(index, &bytes).await
                    };
                    if let Err(error) = sent {
                        return Err(reason_for_lost_connection(inbox, error).await);
                    }
                    progress.add(len as u64);
                }
                Read::End { sha256 } => break sha256,
            }
        };
        writer.send(&Message::FileEnd { file_index: index, sha256: sha256.clone() }).await?;
        sent_files.push(TransferredFile { name: source.name.clone(), size: source.size, sha256, path: None });
        unconfirmed.push(index);
        // A bounded lead keeps a slow receiver (or disk) from falling far behind.
        while unconfirmed.len() >= MAX_UNCONFIRMED_FILES {
            unconfirmed.confirm(next_message(inbox, cancel).await?, files)?;
        }
    }
    while !unconfirmed.is_empty() {
        unconfirmed.confirm(next_message(inbox, cancel).await?, files)?;
    }

    progress.finish();
    on_state(SendState::Completed);
    Ok(SendSummary {
        transfer_id,
        files: sent_files,
        total_bytes,
        resumed_bytes,
        duration_secs: started.elapsed().as_secs_f64(),
    })
}

/// Files whose FILE_RESULT has not arrived yet, in the order they were sent.
#[derive(Default)]
struct Unconfirmed(VecDeque<u32>);

impl Unconfirmed {
    fn push(&mut self, index: u32) {
        self.0.push_back(index);
    }

    fn len(&self) -> usize {
        self.0.len()
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Handles a message from the receiver during the transfer: the next FILE_RESULT, or the
    /// reason it stopped.
    fn confirm(&mut self, message: Message, files: &[FileSource]) -> Result<()> {
        match message {
            Message::FileResult { file_index, ok, .. } if self.0.front() == Some(&file_index) => {
                self.0.pop_front();
                if ok { Ok(()) } else { Err(Error::IntegrityCheckFailed(files[file_index as usize].name.clone())) }
            }
            other => Err(unexpected_while_sending(other)),
        }
    }
}

async fn next_message(inbox: &mut Inbox, cancel: &CancellationToken) -> Result<Message> {
    tokio::select! {
        () = cancel.cancelled() => Err(cancelled()),
        message = inbox.expect() => message,
    }
}

enum Read {
    /// The next `len` bytes of the file, possibly compressed (as one zstd frame).
    Chunk { bytes: Vec<u8>, compressed: bool, len: usize },
    /// The file is fully read; its SHA-256 (hex) covers the whole file, resumed prefix included.
    End { sha256: String },
}

/// Reads (and, if agreed, compresses) the files one after another on its own task, a few
/// chunks ahead of the network.
struct ReadAhead {
    chunks: mpsc::Receiver<Result<Read>>,
    task: tokio::task::JoinHandle<()>,
}

impl ReadAhead {
    fn start(files: Vec<FileSource>, offsets: Vec<u64>, compress: bool) -> Self {
        let mut heuristics = compress.then(Heuristics::new);
        let (sender, chunks) = mpsc::channel(READ_AHEAD_CHUNKS);
        let task = tokio::spawn(async move {
            for (source, offset) in files.iter().zip(offsets) {
                // A closed channel means the transfer ended: stop quietly.
                let ok = match read_file(source, offset, heuristics.as_mut(), &sender).await {
                    Ok(sha256) => sender.send(Ok(Read::End { sha256 })).await.is_ok(),
                    Err(error) => {
                        let _ = sender.send(Err(error)).await;
                        false
                    }
                };
                if !ok {
                    return;
                }
            }
        });
        Self { chunks, task }
    }

    async fn next(&mut self) -> Result<Read> {
        self.chunks.recv().await.unwrap_or_else(|| Err(Error::Io(std::io::Error::other("the file reader stopped"))))
    }
}

impl Drop for ReadAhead {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Streams `source` from `offset` into `chunks` and returns its SHA-256 (hex).
///
/// Compression, when agreed, is the slowest step, so chunks are compressed on several threads
/// at once while the next ones are read, and handed on in order.
async fn read_file(
    source: &FileSource,
    offset: u64,
    mut heuristics: Option<&mut Heuristics>,
    chunks: &mpsc::Sender<Result<Read>>,
) -> Result<String> {
    if let Some(heuristics) = heuristics.as_deref_mut() {
        heuristics.start_file(&source.name);
    }
    let mut file = source.open().await?;
    let mut hasher = Hasher::new();
    // The receiver has the first `offset` bytes. They are only read locally, to hash them:
    // the SHA-256 in FILE_END always covers the whole file.
    if offset > 0 && hash_prefix(&mut file, offset, &mut hasher).await.is_err() {
        return Err(Error::Cancelled(format!("{} changed since the interrupted transfer", source.name)));
    }
    let parallel = std::thread::available_parallelism().map_or(1, usize::from).clamp(1, MAX_PARALLEL_COMPRESSION);
    let mut pending = VecDeque::with_capacity(parallel);
    let mut sent = offset;
    loop {
        let mut chunk = vec![0u8; CHUNK_SIZE];
        let read = file.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        chunk.truncate(read);
        hasher.update(&chunk);
        sent += read as u64;
        if sent > source.size {
            break;
        }
        let next = if heuristics.as_deref_mut().is_some_and(|heuristics| heuristics.should_try(read)) {
            Pending::Compressing(tokio::task::spawn_blocking(move || match compression::compress(&chunk) {
                Some(frame) => Read::Chunk { bytes: frame, compressed: true, len: read },
                None => Read::Chunk { bytes: chunk, compressed: false, len: read },
            }))
        } else {
            Pending::Ready(Read::Chunk { bytes: chunk, compressed: false, len: read })
        };
        pending.push_back(next);
        if pending.len() >= parallel && !hand_on(&mut pending, heuristics.as_deref_mut(), chunks).await? {
            return Err(stopped());
        }
    }
    while !pending.is_empty() {
        if !hand_on(&mut pending, heuristics.as_deref_mut(), chunks).await? {
            return Err(stopped());
        }
    }
    if sent != source.size {
        return Err(Error::Cancelled(format!("{} changed while it was being sent", source.name)));
    }
    Ok(hex::encode(hasher.finalize()))
}

/// A chunk on its way to the network: read, or still being compressed.
enum Pending {
    Ready(Read),
    Compressing(tokio::task::JoinHandle<Read>),
}

/// Passes the oldest pending chunk on. `false` if the transfer is over (nobody is listening).
async fn hand_on(
    pending: &mut VecDeque<Pending>,
    heuristics: Option<&mut Heuristics>,
    chunks: &mpsc::Sender<Result<Read>>,
) -> Result<bool> {
    let read = match pending.pop_front().expect("called with pending chunks") {
        Pending::Ready(read) => read,
        Pending::Compressing(job) => {
            let read = job.await.map_err(|error| Error::Io(std::io::Error::other(error)))?;
            if let (Some(heuristics), Read::Chunk { compressed, .. }) = (heuristics, &read) {
                heuristics.record(*compressed);
            }
            read
        }
    };
    Ok(chunks.send(Ok(read)).await.is_ok())
}

/// The reader's channel closed: the transfer ended without it, so there is no one to tell.
fn stopped() -> Error {
    Error::Cancelled("the transfer ended".into())
}

/// What the receiver's ACCEPT asked for.
struct Accepted {
    resume: Vec<ResumePoint>,
    compression: Option<String>,
}

/// The DETAILS message, prepared on its own task while the receiver looks at the offer
/// (thumbnails take a moment).
struct DetailsJob(tokio::task::JoinHandle<Message>);

impl DetailsJob {
    fn start(transfer_id: String, text: Option<String>, files: &[FileSource]) -> Self {
        let files = files.to_vec();
        Self(tokio::spawn(async move {
            let previews = previews::make(files).await;
            fit_in_frame(Message::Details { transfer_id, text, previews })
        }))
    }
}

impl Drop for DetailsJob {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// A long text with many previews could exceed a frame: previews go first, from the last.
fn fit_in_frame(mut details: Message) -> Message {
    while details.encode().len() + TAG_LENGTH > MAX_FRAME_SIZE {
        let Message::Details { previews, .. } = &mut details else { break };
        if previews.pop().is_none() {
            break;
        }
    }
    details
}

/// Resolves to the prepared DETAILS. Never resolves without a job (its branch is disabled then).
async fn prepared(job: &mut Option<DetailsJob>) -> Result<Message> {
    match job {
        Some(job) => (&mut job.0).await.map_err(|error| Error::Io(std::io::Error::other(error))),
        None => std::future::pending().await,
    }
}

/// Waits for both answers a transfer needs: the receiver's and, for a new device, our user's.
/// Whichever says no first ends it. Once our user has confirmed (at once for a trusted device),
/// the DETAILS go out as soon as they are ready, and always before any file data.
async fn go_ahead<W: AsyncWrite + Unpin>(
    inbox: &mut Inbox,
    writer: &mut ChannelWriter<W>,
    transfer_id: &str,
    pairing: Option<impl Future<Output = bool>>,
    mut details: Option<DetailsJob>,
    cancel: &CancellationToken,
) -> Result<Accepted> {
    let mut confirmed = pairing.is_none();
    let pairing = async move { if let Some(pairing) = pairing { pairing.await } else { true } };
    tokio::pin!(pairing);
    let decision = tokio::time::timeout(DECISION_TIMEOUT, inbox.expect());
    tokio::pin!(decision);
    let mut accepted = None;
    loop {
        if confirmed
            && details.is_none()
            && let Some(accepted) = accepted
        {
            return Ok(accepted);
        }
        tokio::select! {
            () = cancel.cancelled() => return Err(cancelled()),
            ok = &mut pairing, if !confirmed => {
                if !ok {
                    return Err(Error::AuthenticationFailed("the pairing code was not confirmed".into()));
                }
                confirmed = true;
            }
            message = prepared(&mut details), if confirmed && details.is_some() => {
                writer.send(&message?).await?;
                details = None;
            }
            answer = &mut decision, if accepted.is_none() => {
                match answer.map_err(|_| Error::Timeout("waiting for the receiver to accept"))?? {
                    Message::Accept { transfer_id: id, resume, compression } if id == transfer_id => {
                        accepted = Some(Accepted { resume, compression });
                    }
                    Message::Reject { reason, .. } => return Err(Error::Rejected(reason)),
                    Message::Cancel { reason } => return Err(peer_cancelled(reason)),
                    other => return Err(Error::violation(format!("unexpected {}", other.name()))),
                }
            }
        }
    }
}

/// Where to start each file, from the receiver's resume points (validated against our files).
fn resume_offsets(files: &[FileSource], resume: &[ResumePoint]) -> Result<Vec<u64>> {
    let mut offsets = vec![0; files.len()];
    for point in resume {
        let index = point.file_index as usize;
        match files.get(index) {
            Some(file) if point.offset <= file.size => offsets[index] = point.offset,
            _ => return Err(Error::violation("resume point outside the offered files")),
        }
    }
    Ok(offsets)
}

/// A write failed. If the receiver cancelled just before closing, its CANCEL is probably
/// waiting in the inbox: report that rather than a broken pipe.
async fn reason_for_lost_connection(inbox: &mut Inbox, error: Error) -> Error {
    match tokio::time::timeout(Duration::from_secs(1), inbox.expect()).await {
        Ok(Ok(Message::Cancel { reason })) => peer_cancelled(reason),
        _ => error,
    }
}

fn unexpected_while_sending(message: Message) -> Error {
    match message {
        Message::Cancel { reason } => peer_cancelled(reason),
        other => Error::violation(format!("unexpected {} while sending", other.name())),
    }
}

fn peer_cancelled(reason: String) -> Error {
    Error::PeerCancelled { by: "receiver", reason }
}

fn cancelled() -> Error {
    Error::Cancelled("stopped by the sender".into())
}
