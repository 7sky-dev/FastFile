//! # fastfile-core
//!
//! The FastFile engine: everything except the user interface.
//!
//! - [`discovery`]: finding devices on the LAN over UDP multicast.
//! - [`handshake`]: X25519 key exchange + Ed25519 mutual authentication (SIGMA-I style).
//! - [`channel`]: the AES-256-GCM encrypted, length-prefixed frame stream.
//! - [`transfer`]: sender and receiver state machines with streaming SHA-256 verification.
//! - [`service`]: [`FastFile`], the high-level API used by the CLI and the Tauri app.
//!
//! The wire protocol is specified in `docs/PROTOCOL.md`.

pub mod channel;
mod compression;
pub mod constants;
pub mod crypto;
pub mod discovery;
pub mod error;
pub mod files;
pub mod frame;
pub mod handshake;
pub mod home;
#[cfg(feature = "keychain")]
pub mod keychain;
pub mod messages;
pub mod pairing;
mod previews;
pub mod progress;
pub mod service;
pub mod transfer;

pub use crypto::{Fingerprint, Identity};
pub use error::{Error, ErrorKind, Result};
pub use messages::{DeviceInfo, DeviceType, FileMeta};
pub use service::{Event, FastFile, FastFileConfig, IncomingRequest, SendRequest};
pub use transfer::{Decision, ReceiveResult, SendState, SendSummary};
