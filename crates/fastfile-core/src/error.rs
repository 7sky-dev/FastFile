use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Everything that can go wrong in a transfer, phrased so it can be shown to a user.
#[derive(Debug, Error)]
pub enum Error {
    /// The peer sent something that violates the protocol.
    #[error("protocol violation: {0}")]
    ProtocolViolation(String),

    #[error("the other device speaks protocol v{peer}, this one speaks v{ours}")]
    VersionMismatch { peer: u8, ours: u8 },

    /// A signature did not verify or the peer is not who we expected.
    #[error("authentication failed: {0}")]
    AuthenticationFailed(String),

    /// A frame failed AEAD authentication: tampering, corruption or a wrong key.
    #[error("a frame failed authentication (tampered with or corrupted)")]
    DecryptionFailed,

    #[error("{0} is corrupted (SHA-256 mismatch)")]
    IntegrityCheckFailed(String),

    #[error("the receiver declined: {0}")]
    Rejected(String),

    /// Cancelled on this side.
    #[error("cancelled: {0}")]
    Cancelled(String),

    /// Cancelled by the other side. Kept apart so we never echo a CANCEL back.
    #[error("the {by} cancelled the transfer: {reason}")]
    PeerCancelled { by: &'static str, reason: String },

    #[error("{0} timed out")]
    Timeout(&'static str),

    #[error("the connection was closed")]
    ConnectionClosed,

    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Coarse category of an [`Error`], for user interfaces that react differently to each.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorKind {
    /// The receiver declined the offer.
    Rejected,
    /// Cancelled on this side.
    Cancelled,
    /// Cancelled by the other side.
    PeerCancelled,
    Timeout,
    /// The connection failed or was closed.
    Connection,
    /// Authentication, decryption or integrity failure. Possibly an attack.
    Security,
    /// Protocol violation or version mismatch.
    Protocol,
}

impl Error {
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Rejected(_) => ErrorKind::Rejected,
            Self::Cancelled(_) => ErrorKind::Cancelled,
            Self::PeerCancelled { .. } => ErrorKind::PeerCancelled,
            Self::Timeout(_) => ErrorKind::Timeout,
            Self::ConnectionClosed | Self::Io(_) => ErrorKind::Connection,
            Self::AuthenticationFailed(_) | Self::DecryptionFailed | Self::IntegrityCheckFailed(_) => {
                ErrorKind::Security
            }
            Self::ProtocolViolation(_) | Self::VersionMismatch { .. } => ErrorKind::Protocol,
        }
    }

    pub(crate) fn violation(message: impl Into<String>) -> Self {
        Self::ProtocolViolation(message.into())
    }

    /// Whether the other side already knows the transfer is over (so we should not send CANCEL).
    pub(crate) fn is_known_to_peer(&self) -> bool {
        matches!(
            self,
            Self::PeerCancelled { .. }
                | Self::Rejected(_)
                | Self::IntegrityCheckFailed(_)
                | Self::ConnectionClosed
                | Self::DecryptionFailed
        )
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
