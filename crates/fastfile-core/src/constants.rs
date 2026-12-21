//! Protocol constants. Changing any of these is a wire-protocol change.

use std::net::Ipv4Addr;
use std::time::Duration;

/// Wire protocol version, sent in the first handshake message.
pub const PROTOCOL_VERSION: u8 = 1;

/// Domain-separation label mixed into every hash, KDF and signature.
pub const PROTOCOL_LABEL: &str = "FastFile/1";

/// Administratively scoped multicast group: never routed beyond the local network.
pub const DISCOVERY_MULTICAST_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 77);
pub const DISCOVERY_PORT: u16 = 53_317;
pub const ANNOUNCE_INTERVAL: Duration = Duration::from_secs(3);
pub const PEER_TTL: Duration = Duration::from_secs(10);
pub const MAX_DISCOVERY_PACKET: usize = 2_048;

/// Payload of one DATA frame: large enough to amortise per-frame overhead,
/// small enough for smooth progress and low memory use.
pub const CHUNK_SIZE: usize = 128 * 1024;
/// How many chunks the sender reads from disk ahead of the network.
pub const READ_AHEAD_CHUNKS: usize = 8;
/// How many files the sender may send before the receiver has confirmed them. Hides the round
/// trip per file (thousands of photos), while a slow receiver can only fall this far behind.
pub const MAX_UNCONFIRMED_FILES: usize = 64;
/// How many received files the receiver finishes (flush + rename) at once.
pub const PARALLEL_COMMITS: usize = 8;

/// Longest text message (clipboard, a link, a note), in UTF-8 bytes.
pub const MAX_TEXT_BYTES: usize = 100_000;

/// Photo thumbnails shown with an offer, at most.
pub const MAX_PREVIEWS: usize = 12;
/// Largest thumbnail (a JPEG), in bytes before base64.
pub const MAX_PREVIEW_BYTES: usize = 48 * 1024;

/// Upper bound on any frame, so a malicious peer cannot make us allocate unbounded memory.
pub const MAX_FRAME_SIZE: usize = 1024 * 1024;

pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a receiver that stopped a transfer keeps reading, so the sender gets its CANCEL.
pub const CANCEL_LINGER: Duration = Duration::from_secs(2);
/// How long the sender waits for a human to accept or reject.
pub const DECISION_TIMEOUT: Duration = Duration::from_mins(2);
/// A connection with no traffic for this long is considered dead. Exceeds [`DECISION_TIMEOUT`].
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(150);

/// Transfers received at the same time; further connections are refused until one ends.
pub const MAX_CONCURRENT_RECEIVES: usize = 4;
/// Of those, at most this many from one device (IP address).
pub const MAX_CONNECTIONS_PER_HOST: usize = 2;

/// How long the partial file of an interrupted transfer is kept for resuming.
pub const PARTIAL_FILE_MAX_AGE: Duration = Duration::from_hours(7 * 24);
