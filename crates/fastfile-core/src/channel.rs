//! The encrypted message channel built by the handshake.
//!
//! Each frame on the wire is `u32 length || AES-256-GCM(message)`, with the length header as
//! associated data. The channel is split into a reader and a writer half, each with its own key
//! and nonce counter, so a transfer can stream data while listening for a CANCEL.

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::constants::IDLE_TIMEOUT;
use crate::crypto::{DirectionalCipher, TAG_LENGTH};
use crate::error::{Error, Result};
use crate::frame::{FRAME_HEADER_LENGTH, frame_header, read_frame};
use crate::messages::Message;

#[derive(Debug)]
pub struct ChannelReader<R> {
    reader: R,
    cipher: DirectionalCipher,
}

impl<R: AsyncRead + Unpin> ChannelReader<R> {
    pub(crate) fn new(reader: R, cipher: DirectionalCipher) -> Self {
        Self { reader, cipher }
    }

    /// The next message, or `None` if the peer closed the connection cleanly.
    pub async fn receive(&mut self) -> Result<Option<Message>> {
        let Some(mut frame) = read_frame(&mut self.reader).await? else {
            return Ok(None);
        };
        let header = frame_header(frame.len())?;
        self.cipher.open_in_place(&mut frame, &header)?;
        Message::decode(frame).map(Some)
    }

    /// Like [`receive`](Self::receive), but a closed connection is an error.
    pub async fn expect(&mut self) -> Result<Message> {
        self.receive().await?.ok_or(Error::ConnectionClosed)
    }
}

impl<R: AsyncRead + Unpin + Send + 'static> ChannelReader<R> {
    /// Moves reading to a background task.
    ///
    /// The returned [`Inbox`] is cancel-safe (unlike a half-read frame), so it can be used in
    /// `select!`. Its small bounded queue keeps TCP backpressure intact.
    pub fn into_inbox(mut self) -> Inbox {
        let (sender, receiver) = mpsc::channel(8);
        let task = tokio::spawn(async move {
            loop {
                // A peer that goes silent for this long is gone (or holding the connection open
                // on purpose); both sides' waits for a human are shorter.
                let next = tokio::time::timeout(IDLE_TIMEOUT, self.receive())
                    .await
                    .unwrap_or(Err(Error::Timeout("waiting for the other device")));
                let stop = !matches!(next, Ok(Some(_)));
                if sender.send(next).await.is_err() || stop {
                    break;
                }
            }
        });
        Inbox { receiver, task }
    }
}

/// Messages read by a background task. Dropping it stops the task.
#[derive(Debug)]
pub struct Inbox {
    receiver: mpsc::Receiver<Result<Option<Message>>>,
    task: JoinHandle<()>,
}

impl Inbox {
    /// The next message. A closed connection is an error. Cancel-safe.
    pub async fn expect(&mut self) -> Result<Message> {
        match self.receiver.recv().await {
            Some(Ok(Some(message))) => Ok(message),
            Some(Ok(None)) | None => Err(Error::ConnectionClosed),
            Some(Err(error)) => Err(error),
        }
    }

    /// A message that has already arrived, if any. Never waits.
    pub fn try_next(&mut self) -> Option<Result<Message>> {
        match self.receiver.try_recv() {
            Ok(Ok(Some(message))) => Some(Ok(message)),
            Ok(Ok(None)) | Err(mpsc::error::TryRecvError::Disconnected) => Some(Err(Error::ConnectionClosed)),
            Ok(Err(error)) => Some(Err(error)),
            Err(mpsc::error::TryRecvError::Empty) => None,
        }
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Debug)]
pub struct ChannelWriter<W> {
    writer: W,
    cipher: DirectionalCipher,
    buffer: Vec<u8>,
}

impl<W: AsyncWrite + Unpin> ChannelWriter<W> {
    pub(crate) fn new(writer: W, cipher: DirectionalCipher) -> Self {
        Self { writer, cipher, buffer: Vec::new() }
    }

    /// Encrypts and sends one message. Waiting on the socket is what gives us backpressure.
    pub async fn send(&mut self, message: &Message) -> Result<()> {
        self.send_with(|buffer| message.encode_into(buffer)).await
    }

    /// Sends a DATA message straight from a borrowed buffer.
    pub async fn send_data(&mut self, file_index: u32, chunk: &[u8]) -> Result<()> {
        self.send_with(|buffer| Message::encode_data_into(buffer, file_index, chunk)).await
    }

    /// Sends a chunk the caller compressed as one zstd frame (DATA_ZSTD).
    pub(crate) async fn send_compressed_data(&mut self, file_index: u32, frame: &[u8]) -> Result<()> {
        self.send_with(|buffer| Message::encode_compressed_data_into(buffer, file_index, frame)).await
    }

    async fn send_with(&mut self, encode: impl FnOnce(&mut Vec<u8>)) -> Result<()> {
        // Encode straight after a placeholder header and encrypt in place: one buffer, reused
        // for every frame, one copy of the payload.
        self.buffer.clear();
        self.buffer.extend_from_slice(&[0; FRAME_HEADER_LENGTH]);
        encode(&mut self.buffer);
        let header = frame_header(self.buffer.len() - FRAME_HEADER_LENGTH + TAG_LENGTH)?;
        self.buffer[..FRAME_HEADER_LENGTH].copy_from_slice(&header);
        let tag = self.cipher.seal_in_place(&mut self.buffer[FRAME_HEADER_LENGTH..], &header)?;
        self.buffer.extend_from_slice(&tag);
        self.writer.write_all(&self.buffer).await?;
        Ok(())
    }

    /// Flushes and half-closes the connection, so the peer reads a clean end of stream.
    pub async fn close(&mut self) {
        let _ = self.writer.shutdown().await;
    }
}
