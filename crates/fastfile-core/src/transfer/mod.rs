//! Transfer state machines, run over an authenticated channel.
//!
//! ```text
//! sender:   OFFER ─▶ [DETAILS ─▶] (ACCEPT | REJECT) ◀─ ; per file: DATA* ─▶ FILE_END ─▶ ◀─ FILE_RESULT
//! receiver: mirrors it, validating every step
//! ```
//! DETAILS (a text, photo previews) may come before or after ACCEPT, but always before data.
//! ACCEPT may list resume points: files the receiver kept from an interrupted transfer, which
//! the sender continues from the given offset instead of sending again.
//! Either side may send CANCEL at any time.

mod receiver;
mod sender;

use std::path::PathBuf;

use serde::Serialize;

pub use receiver::{IncomingTransfer, receive_files};
pub use sender::send_files;

use crate::files::FileSource;
use crate::messages::Preview;

/// What came with an offer besides the file list: a text message and photo thumbnails.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfferDetails {
    pub text: Option<String>,
    pub previews: Vec<Preview>,
}

/// What one transfer sends: a text message, files, or both.
#[derive(Debug, Clone, Copy)]
pub struct Outgoing<'a> {
    pub files: &'a [FileSource],
    pub text: Option<&'a str>,
    /// Offer zstd for the file data.
    pub compression: bool,
}

/// The receiver's answer to an offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Accept,
    Reject(String),
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SendState {
    Connecting,
    Handshake,
    AwaitingDecision,
    Transferring,
    Completed,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferredFile {
    pub name: String,
    pub size: u64,
    pub sha256: String,
    /// Where the receiver saved it (`None` on the sending side).
    pub path: Option<PathBuf>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendSummary {
    pub transfer_id: String,
    pub files: Vec<TransferredFile>,
    pub total_bytes: u64,
    /// Bytes the receiver already had from an interrupted transfer, so they were not sent again.
    pub resumed_bytes: u64,
    pub duration_secs: f64,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum ReceiveResult {
    #[serde(rename_all = "camelCase")]
    Rejected { transfer_id: String },
    #[serde(rename_all = "camelCase")]
    Completed {
        transfer_id: String,
        /// The text message that came with the transfer, if any.
        text: Option<String>,
        files: Vec<TransferredFile>,
        total_bytes: u64,
        /// Bytes that were already here from an interrupted transfer and not sent again.
        resumed_bytes: u64,
        duration_secs: f64,
    },
}
